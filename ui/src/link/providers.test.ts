import { registerDom } from "@taji/kit/test/dom";
import { expect, test } from "bun:test";

registerDom("http://localhost/app/?n=mock");
globalThis.fetch = (() => new Promise<Response>(() => {})) as unknown as typeof fetch;
const { queryClient } = await import("@taji/plugin/window");
const { holdFrames } = await import("@taji/plugin/host");
const { provider } = await import("@taji/kit/link/forms");
const { followPlugins } = await import("./providers");

test("a plugin row's declared mark is loaded under the phone's frame key; a row with none has none", () => {
  const key = "0123456789abcdef".repeat(4);
  holdFrames(key);
  try {
    void followPlugins();
    queryClient.setQueryData(["read", "plugins"], [{ id: "schwab", mark: { src: "/plugin/schwab/mark", optical: null } }, { id: "echo", mark: null }]);
    expect(provider("schwab")?.mark).toEqual({ src: `/plugin/schwab/mark?key=${key}`, optical: null });
    expect(provider("echo")?.mark).toBeNull();
  } finally {
    holdFrames("");
  }
});
