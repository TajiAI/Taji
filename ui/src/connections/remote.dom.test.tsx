import { afterEach, expect, setSystemTime, test } from "bun:test";
import { press, registerDom, until } from "@taji/kit/test/dom";
import type { RemoteNode, RemoteSession } from "./Remote";

registerDom();
const refused = new Response(JSON.stringify({ error: "unknown", say: "No phone by that name." }), { status: 404, headers: { "content-type": "application/json" } });
const posts: { url: string; body: unknown }[] = [];
globalThis.fetch = ((url: string, init?: RequestInit) => {
  if (init?.method !== "POST") return new Promise<Response>(() => {});
  posts.push({ url: String(url), body: JSON.parse(String(init.body)) });
  return /remote\/(forget|sign_out)/.test(String(url)) ? Promise.resolve(refused.clone()) : new Promise<Response>(() => {});
}) as unknown as typeof fetch;

const { act } = await import("react");
const { createRoot } = await import("react-dom/client");
const { QueryClient, QueryClientProvider } = await import("@tanstack/react-query");
const { queryClient } = await import("@taji/plugin/window");
const { default: Remote, agentName, sessionName } = await import("./Remote");

let host: HTMLElement | null = null;
let mounted: ReturnType<typeof createRoot> | null = null;

afterEach(async () => {
  if (mounted) await act(async () => mounted!.unmount());
  document.body.innerHTML = "";
  queryClient.clear();
  mounted = null;
  host = null;
});

const find = (eid: string) => document.querySelector<HTMLElement>(`[data-eid="${eid}"]`);
const FORM = {
  form: "tailscale",
  title: "Remote Control",
  post: { route: "remote/link", body: {} },
  after_open: { to: "https://login.tailscale.com/admin/machines", label: "Turn off key expiry" },
};
const ON: RemoteNode = {
  state: "on",
  via: "Tailscale",
  error: null,
  host: "taji.tail-test.ts.net",
  owner: null,
  expires_utc: null,
  open: null,
  devices: [{ id: "dev_2", name: "Pixel 9", paired_utc: 1, seen_utc: null, synced: false, sessions: [] }],
};

test("a refusal said in one confirm is gone from the next: Forget refused, Keep, then Sign out reads its own words", async () => {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false, gcTime: Infinity, staleTime: Infinity } } });
  client.setQueryData(["read", "link/forms"], { forms: [FORM] });
  client.setQueryData(["read", "remote"], ON);
  client.setQueryData(["read", "flows"], {});
  host = document.body.appendChild(document.createElement("div"));
  mounted = createRoot(host);
  await act(async () => mounted!.render(<QueryClientProvider client={client}><Remote /></QueryClientProvider>));

  await press(find("remote.more")!);
  await press(find("remote.device.dev_2.forget")!);
  await press(find("remote.forget.go")!);
  expect(find("remote.forget.confirm")!.textContent).not.toContain("It can no longer open Taji.");

  await act(async () => [...find("remote.forget.confirm")!.querySelectorAll("button")].find((one) => one.textContent === "Keep")!.click());
  await press(find("remote.more")!);
  await press(find("remote.unlink")!);
  expect(find("remote.unlink.confirm")!.textContent).toContain("Your phones cannot reach Taji until you sign in again.");
});

const caption = async (node: RemoteNode) => {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false, gcTime: Infinity, staleTime: Infinity } } });
  client.setQueryData(["read", "link/forms"], { forms: [FORM] });
  client.setQueryData(["read", "remote"], node);
  client.setQueryData(["read", "flows"], {});
  host = document.body.appendChild(document.createElement("div"));
  mounted = createRoot(host);
  await act(async () => mounted!.render(<QueryClientProvider client={client}><Remote /></QueryClientProvider>));
  return find("remote.state")!.textContent;
};

test("a refusal word reads as the row's words: Signed out for signed_out, Stopped for any other", async () => {
  expect(await caption({ ...ON, state: "off", error: "signed_out" })).toBe("Signed out");
  await act(async () => mounted!.unmount());
  expect(await caption({ ...ON, state: "off", error: "unanswered" })).toBe("Stopped");
});

test("reconnecting reads Reconnecting, not its sentence as a failure, and stays on with its menu", async () => {
  const why = "Tailscale: taji.tail-test.ts.net stopped answering from the internet";
  expect(await caption({ ...ON, state: "reconnecting", error: why })).toBe("Reconnecting");
  expect(find("remote.state")!.querySelector(".failed")).toBeNull();
  expect(find("remote.more")).not.toBeNull();
  await press(find("remote.more")!);
  expect(find("remote.link")!.textContent).toBe("Turn off Remote Control");
});

test("the row carries no switch: never set up it says Not set up with Set up; on, On · its host, Turn off in •••", async () => {
  expect(await caption({ ...ON, state: "unset", host: null, devices: [] })).toBe("Not set up");
  expect(find("remote.setup")!.textContent).toBe("Set up");
  expect(find("remote.more")).toBeNull();
  expect(document.querySelector('[role="switch"]')).toBeNull();
  await act(async () => mounted!.unmount());
  expect(await caption(ON)).toBe("On · taji.tail-test.ts.net");
  expect(find("remote.setup")).toBeNull();
  expect(document.querySelector('[role="switch"]')).toBeNull();
  await press(find("remote.more")!);
  await press(find("remote.link")!);
  expect(posts).toContainEqual({ url: expect.stringMatching(/\/verb\/remote\/stop$/), body: {} });
});

test("while reconnecting, the menu's first line says why", async () => {
  const why = "Tailscale: taji.tail-test.ts.net stopped answering from the internet";
  await open({ ...ON, state: "reconnecting", error: why });
  expect(find("remote.why")!.textContent).toBe(why);
});

test("a relaunch's resume with a phone kept reads Turning on", async () => {
  expect(await caption({ ...ON, state: "linking", host: null })).toBe("Turning on");
});

const SAFARI = "Mozilla/5.0 (iPhone; CPU iPhone OS 26_1 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/26.1 Mobile/15E148 Safari/604.1";
const ANDROID = "Mozilla/5.0 (Linux; Android 15; Pixel 9) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/130.0.0.0 Mobile Safari/537.36";
const MAC = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/130.0.0.0 Safari/537.36";

test("agentName shortens a User-Agent to its browser on its device; a Home Screen app names itself", () => {
  expect(agentName(SAFARI)).toBe("Safari on iPhone");
  expect(agentName(ANDROID)).toBe("Chrome on Android");
  expect(agentName(MAC)).toBe("Chrome on Mac");
  expect(agentName("curl/8.0")).toBe("Browser on a device");
  expect(agentName(null)).toBe("Browser");
  const app: RemoteSession = { id: "s", signed_in_utc: 1, seen_utc: 1, ip: null, via: null, app: true, agent: SAFARI, current: false };
  expect(sessionName(app)).toBe("Home Screen app on iPhone");
  expect(sessionName({ ...app, app: false })).toBe("Safari on iPhone");
});

const SESSIONS: RemoteSession[] = [
  { id: "s_now", signed_in_utc: 1_790_000_000, seen_utc: 1_790_000_100, ip: "203.0.113.24", via: "internet", app: false, agent: SAFARI, current: true },
  { id: "s_old", signed_in_utc: 1_780_000_000, seen_utc: 1_780_000_100, ip: null, via: null, app: true, agent: SAFARI, current: false },
];

const open = async (node: RemoteNode) => {
  const client = new QueryClient({ defaultOptions: { queries: { retry: false, gcTime: Infinity, staleTime: Infinity } } });
  client.setQueryData(["read", "link/forms"], { forms: [FORM] });
  client.setQueryData(["read", "remote"], node);
  client.setQueryData(["read", "flows"], {});
  host = document.body.appendChild(document.createElement("div"));
  mounted = createRoot(host);
  await act(async () => mounted!.render(<QueryClientProvider client={client}><Remote /></QueryClientProvider>));
  await press(find("remote.more")!);
};
const phone = { ...ON.devices[0]!, sessions: SESSIONS };

test("the menu lists a phone's sessions in order, This session only on the current one, none with a token", async () => {
  await open({ ...ON, devices: [phone] });
  const now = find("remote.session.s_now")!.textContent!;
  const old = find("remote.session.s_old")!.textContent!;
  expect(now).toContain("Safari on iPhone");
  expect(now).toContain("This session · 203.0.113.24 · internet · since ");
  expect(old).toContain("Home Screen app on iPhone");
  expect(old).not.toContain("This session");
  expect(old).not.toContain("null");
  expect(find("remote.session.s_now")!.compareDocumentPosition(find("remote.session.s_old")!) & Node.DOCUMENT_POSITION_FOLLOWING).toBeTruthy();
});

test("Sign out asks first, posts remote/sign_out with the session, and a refusal shows in the confirm", async () => {
  await open({ ...ON, devices: [phone] });
  posts.length = 0;
  await press(find("remote.session.s_old.sign_out")!);
  expect(find("remote.sign_out.confirm")!.textContent).toContain("It closes now. Unlock with your passkey to come back.");
  expect(posts).toEqual([]);
  await press(find("remote.sign_out.go")!);
  expect(posts).toEqual([{ url: "/verb/remote/sign_out", body: { session: "s_old" } }]);
  expect(find("remote.sign_out.confirm")!.textContent).toContain("Unknown");
  await act(async () => [...find("remote.sign_out.confirm")!.querySelectorAll("button")].find((one) => one.textContent === "Keep")!.click());
  await press(find("remote.more")!);
  await press(find("remote.session.s_now.sign_out")!);
  expect(find("remote.sign_out.confirm")!.textContent).toContain("This page closes now. Unlock with your passkey to come back.");
});

test("opening the menu re-reads remote and shows the fresh sessions", async () => {
  const prevFetch = globalThis.fetch;
  const reads: string[] = [];
  const fresh: RemoteNode = {
    ...ON,
    devices: [{ ...ON.devices[0]!, sessions: [SESSIONS[0]!] }],
  };
  globalThis.fetch = ((url: string, init?: RequestInit) => {
    if (init?.method !== "POST") {
      reads.push(String(url));
      return Promise.resolve(Response.json(fresh));
    }
    return prevFetch(url, init);
  }) as unknown as typeof fetch;
  try {
    queryClient.setQueryData(["read", "link/forms"], { forms: [FORM] });
    queryClient.setQueryData(["read", "remote"], { ...ON, devices: [phone] });
    queryClient.setQueryData(["read", "flows"], {});
    host = document.body.appendChild(document.createElement("div"));
    mounted = createRoot(host);
    await act(async () => mounted!.render(<QueryClientProvider client={queryClient}><Remote /></QueryClientProvider>));
    await press(find("remote.more")!);
    await until(() => find("remote.session.s_old") === null);
    expect(reads).toContain("/read/remote");
    expect(find("remote.session.s_now")).not.toBeNull();
    expect(find("remote.session.s_old")).toBeNull();
  } finally {
    globalThis.fetch = prevFetch;
  }
});

test("on the phone, Turn off key expiry opens after_open.to in a new tab and posts nothing; in the window it posts flow/open", async () => {
  const held = window.location.href;
  const now = 1_800_000_000;
  setSystemTime(new Date(now * 1000));
  const realOpen = window.open;
  const opened: unknown[][] = [];
  window.open = ((...args: unknown[]) => {
    opened.push(args);
    return null;
  }) as typeof window.open;
  try {
    (window as unknown as { happyDOM?: { setURL(url: string): void } }).happyDOM?.setURL("https://taji.example.ts.net/app/");
    posts.length = 0;
    await open({ ...ON, expires_utc: now + 3600 });
    expect(find("remote.expiry")!.textContent).toBe("Turn off key expiry");
    await press(find("remote.expiry")!);
    expect(opened).toEqual([["https://login.tailscale.com/admin/machines", "_blank", "noopener"]]);
    expect(posts).toEqual([]);

    await act(async () => mounted!.unmount());
    mounted = null;
    document.body.innerHTML = "";
    opened.length = 0;
    (window as unknown as { happyDOM?: { setURL(url: string): void } }).happyDOM?.setURL(held);
    await open({ ...ON, expires_utc: now + 3600 });
    expect(find("remote.expiry")!.textContent).toBe("Turn off key expiry");
    await press(find("remote.expiry")!);
    expect(opened).toEqual([]);
    expect(posts).toEqual([{ url: "/verb/flow/open", body: { flow: "tailscale", step: "after" } }]);
  } finally {
    setSystemTime();
    window.open = realOpen;
    (window as unknown as { happyDOM?: { setURL(url: string): void } }).happyDOM?.setURL(held);
  }
});
