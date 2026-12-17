import { expect, test } from "bun:test";
import { holdSounds, playSound, setSoundToken } from "./sounds";

test("holding the sounds fetches each behind the page's own reads", () => {
  const asked: (RequestInit | undefined)[] = [];
  const held = { AudioContext: globalThis.AudioContext, fetch: globalThis.fetch };
  Object.assign(globalThis, {
    AudioContext: class {},
    fetch: (_: string, init?: RequestInit) => (asked.push(init), new Promise(() => {})),
  });
  holdSounds();
  Object.assign(globalThis, held);
  expect(asked.length).toBeGreaterThan(0);
  expect(asked.every((init) => init?.priority === "low")).toBe(true);
});

test("playing one of the user's sounds fetches with the token header", async () => {
  const asked: { url: string; headers: Headers }[] = [];
  const held = { AudioContext: globalThis.AudioContext, fetch: globalThis.fetch };
  Object.assign(globalThis, {
    AudioContext: class {
      decodeAudioData = async () => null;
    },
    fetch: (url: string, init?: RequestInit) => {
      asked.push({ url, headers: new Headers(init?.headers) });
      return Promise.resolve(new Response(new Uint8Array([1]), { status: 200 }));
    },
  });
  setSoundToken(() => "tok-1");
  try {
    await playSound("Desk bell", 0.5, [{ name: "Desk bell", file: "desk-bell.wav" }]);
  } finally {
    setSoundToken(() => "");
    Object.assign(globalThis, held);
  }
  expect(asked).toHaveLength(1);
  expect(asked[0]!.url).toBe("/app/sounds/desk-bell.wav");
  expect(asked[0]!.headers.get("x-taji-token")).toBe("tok-1");
});
