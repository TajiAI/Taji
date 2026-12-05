import { expect, test } from "bun:test";
import { clean } from "../src/profile";

test("the page's session loses its service workers, Cache Storage and caches, and keeps its own storage", async () => {
  const calls: unknown[] = [];
  const session = {
    clearStorageData: async (opts?: unknown) => void calls.push(["storage", opts]),
    clearCache: async () => void calls.push(["cache"]),
    clearCodeCaches: async (opts: unknown) => void calls.push(["code", opts]),
  };
  await clean(session);
  expect(calls).toEqual([["storage", { storages: ["serviceworkers", "cachestorage"] }], ["cache"], ["code", {}]]);
});
