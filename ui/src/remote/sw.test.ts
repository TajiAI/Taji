import { beforeAll, expect, test } from "bun:test";
import { readFileSync } from "node:fs";
import { stampWorker } from "../../vite.config";

type Heard = { request: { mode: string }; respondWith(answer: Promise<Response>): void; waitUntil(work: Promise<unknown>): void };
const on: Record<string, (event: Heard) => void> = {};
const cached = new Map<string, Response>();
const stores = new Set<string>(["offline", "offline-0000"]);
let opened = "";
let network: () => Promise<Response> = () => Promise.reject(new TypeError("offline"));

beforeAll(async () => {
  Object.assign(globalThis, {
    self: { addEventListener: (type: string, hear: (event: Heard) => void) => (on[type] = hear), skipWaiting: () => Promise.resolve(), clients: { claim: () => Promise.resolve() } },
    caches: {
      keys: async () => [...stores],
      delete: async (name: string) => stores.delete(name),
      open: async (name: string) => (stores.add((opened = name)), { addAll: async (urls: string[]) => urls.forEach((url) => cached.set(url, new Response(`cached ${url}`))) }),
      match: async (url: string) => cached.get(url),
    },
    fetch: () => network(),
  });
  // Loaded as the browser runs it, a classic script on `self`, so by path rather than as a typed module.
  await import(new URL("../../public/sw.js", import.meta.url).href);
  const work: Promise<unknown>[] = [];
  on.install!({ request: { mode: "" }, respondWith: () => {}, waitUntil: (w) => void work.push(w) });
  await Promise.all(work);
  on.activate!({ request: { mode: "" }, respondWith: () => {}, waitUntil: (w) => void work.push(w) });
  await Promise.all(work);
});

/** What the worker answers a request in `mode`, or null when it leaves it to the browser. */
function heard(mode: string): Promise<Response> | null {
  let answer: Promise<Response> | null = null;
  on.fetch!({ request: { mode }, respondWith: (a) => (answer = a), waitUntil: () => {} });
  return answer;
}

test("a navigation the network cannot answer gets the cached offline page", async () => {
  network = () => Promise.reject(new TypeError("offline"));
  expect(await (await heard("navigate"))!.text()).toBe("cached /app/offline.html");
});

test("a navigation the network answers gets the network's answer", async () => {
  network = async () => new Response("the page");
  expect(await (await heard("navigate"))!.text()).toBe("the page");
});

test("any other request is left to the browser", () => {
  expect(heard("cors")).toBeNull();
  expect(heard("no-cors")).toBeNull();
});

test("activating keeps the current cache alone, so a stale page cannot outlive its release", () => {
  expect([...stores]).toEqual([opened]);
});

const at = (file: string) => readFileSync(new URL(`../../public/${file}`, import.meta.url), "utf8");

test("the built worker's cache name follows the offline page's content, so a copy change reinstalls it", () => {
  const stamped = (offline: string) => stampWorker(at("sw.js"), offline);
  expect(stamped("<p>a</p>")).toBe(stamped("<p>a</p>"));
  expect(stamped("<p>a</p>")).not.toBe(stamped("<p>b</p>"));
  expect(stamped("<p>a</p>")).not.toContain("__OFFLINE_HASH__");
});

test("a worker with nothing to stamp fails the build", () => {
  expect(() => stampWorker("const x = 1;", "<p>a</p>")).toThrow("__OFFLINE_HASH__");
});
