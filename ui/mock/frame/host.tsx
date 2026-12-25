// The framed proof's host page over the fake kernel's `screener` scene (`get/screener` rows): one column, half the
// window, holding the Screener inline in this realm (`?mode=inline`), framed
// (`?mode=framed`), or the quotes pane framed (`?mode=quotes`). A Close button removes the column, a button brings it
// back; a keymap bound here has `escape` close the topmost overlay, and `panel` and `undo` record themselves. `__keys` and
// `__verbs` are what the proof reads. Each `Framed` is held to a literal grant: its entry's one pane and the one product it reads, no verb or claim.
import "@taji/kit/fonts.css";
import "@taji/kit/tokens.css";
import "@taji/kit/base.css";
import "@taji/kit/warm.css";
import { useState } from "react";
import { createRoot } from "react-dom/client";
import { bindKeys } from "@taji/kit/shell/keys";
import { boot, closeTopmost, connect, Framed, loadSettings, Realm, watchInput, type Grant } from "@taji/plugin/host";
import Screener from "../../../plugins/screener/ui/Screener";
import { install } from "../app/kernel";
import { SCENES } from "../app/scenes";

const mode = new URLSearchParams(location.search).get("mode") ?? "inline";
const scene = SCENES.find((one) => one.id === "screener")!;
install(scene);
const chart = Object.keys(scene.tree)
  .find((key) => key.endsWith("/chart/1/view"))!
  .replace(/\/view$/, "");

const proof = window as unknown as { __keys: string[]; __verbs: string[]; __chart: string };
proof.__keys = [];
proof.__verbs = [];
proof.__chart = chart;
const kernel = window.fetch;
window.fetch = ((input: RequestInfo | URL, init?: RequestInit) => {
  const path = new URL(new Request(input, init).url).pathname;
  if (path.startsWith("/verb/")) proof.__verbs.push(path.slice("/verb/".length));
  return kernel(input, init);
}) as typeof fetch;
const none = () => {};
const grant = (id: string, name: string, read: string): Grant => ({ name, verbs: [], claims: [], reads: [read], offer: { id, panes: [id], items: [] }, written: false, trades: false });
bindKeys({
  interval: none, symbol: none, prompt: none, askPane: none, showTable: none, revert: none, versions: none, indicators: none, voice: none, alert: none, ticket: none, redo: none, fullscreen: none,
  layoutStep: none, maximize: none, closePane: none, splitRight: none, newLayout: none, settings: none, catalog: none, shortcuts: none, newConversation: none, search: none, chartStep: () => false, autoTimeframe: none, bar: none,
  undo: () => void proof.__keys.push("undo"),
  dock: () => void proof.__keys.push("dock"),
  dockApp: none,
  escape: closeTopmost,
  keep: none,
  editOrder: none,
});

function Column() {
  const [open, setOpen] = useState(true);
  if (!open) return <button data-eid="reopen" onClick={() => setOpen(true)}>Screener</button>;
  const props = { chart };
  return (
    <div data-eid="column" style={{ width: "50%", height: "100%" }}>
      <button data-eid="close" style={{ position: "absolute", right: 0 }} onClick={() => setOpen(false)}>Close</button>
      {mode === "inline" ? (
        <Screener {...props} />
      ) : mode === "quotes" ? (
        <Framed src="quotes.html" plugin="quotes" region="panes" id="quotes" props={props} grant={grant("quotes", "Quotes", "quotes")} seat="quotes" />
      ) : (
        <Framed src="screener.html" plugin="screener" region="panes" id="screener" props={props} grant={grant("screener", "Screener", "screener")} seat="screener" />
      )}
    </div>
  );
}

history.replaceState(null, "", `${location.pathname}?n=mock`);
await boot();
await loadSettings();
connect();
watchInput();
// A framed pane follows the book's pick (`usePickedAccount`), read through the realm's providers as the window's root reads it.
createRoot(document.getElementById("root")!).render(
  <Realm>
    <Column />
  </Realm>,
);
