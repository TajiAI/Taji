// The sheet's entry over the fake kernel. In a scene's window it is the frame `kernel.ts` stands in for the view, on
// the page's own fake kernel, so what it posts the page hears; opened alone, on a kernel of its own.
// The kit's sheets first, as the page entry links them, so the lazy sheet's vault.css never precedes base.css.
import "@taji/kit/fonts.css";
import "@taji/kit/tokens.css";
import "@taji/kit/base.css";
import "@taji/kit/warm.css";
import { install } from "../kernel";
import { SCENES } from "../scenes";

type Host = typeof globalThis & { __sheetClose: () => Promise<void>; __sheetPlaced: () => number; };
const want = new URLSearchParams(location.search).get("scene");
const scene = SCENES.find((s) => s.id === want) ?? SCENES[0]!;
const host = window.parent !== window ? (window.parent as unknown as Host) : null;
/** The page's fake socket, its frames' bytes copied into this realm: `state/socket.ts` reads only an `ArrayBuffer` of its own. */
function Socket(url: string) {
  const ws = new host!.WebSocket(url);
  let heard: ((event: MessageEvent) => void) | null = null;
  Object.defineProperty(ws, "onmessage", {
    get: () => heard && ((event: MessageEvent) => heard!(new MessageEvent("message", { data: new Uint8Array(event.data).slice().buffer }))),
    set: (to: typeof heard) => void (heard = to),
  });
  return ws;
}
if (host) Object.assign(window, { fetch: host.fetch, WebSocket: Socket, taji: { close: () => host.__sheetClose(), placed: () => host.__sheetPlaced() } });
else install(scene);
const replace = history.replaceState.bind(history);
history.replaceState = (data, unused, url) => replace(data, unused, url === "/app/sheet/" ? `/app/sheet/?scene=${scene.id}` : url);
await import("../../../src/sheet/main");
