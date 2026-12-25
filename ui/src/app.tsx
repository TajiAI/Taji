import { StrictMode, type ReactNode } from "react";
import { createRoot } from "react-dom/client";
import CapturePage from "./capture/Page";
import Failed from "./failed";
import AgentPage from "./agent/Window";
import { readOpening } from "./shell/asked";
import Monitor from "./shell/Monitor";
import Shell from "./shell/Shell";
import builtin from "./shell/builtin";
import plugins from "virtual:taji-plugins";
import { askPasskey, connect, Contained, holdToken, loadSettings, Realm, register, watchInput, wireToken } from "@taji/plugin/host";
import { forceWebGL } from "@taji/kit/art/gl";
import { setSoundToken } from "@taji/kit/trade/sounds";
import { followPlugins } from "./link/providers";
import HomeHint from "./remote/HomeHint";
import Linked from "./remote/Linked";
import Pair from "./remote/Pair";
import StepUp, { stepUp } from "./remote/StepUp";
import { unbooted, WORKER, workerScript } from "./remote/unbooted";
import Unlock from "./remote/Unlock";

type TrustedTypes = { createPolicy(name: string, rules: { createScriptURL(url: string): string }): { createScriptURL(url: string): unknown } };

/** The phone's offline page (`public/sw.js`); the window is loopback `http:` and never registers. */
function registerWorker(): void {
  if (location.protocol !== "https:") return;
  const types = (globalThis as { trustedTypes?: TrustedTypes }).trustedTypes;
  // Under `require-trusted-types-for 'script'` the URL must be a TrustedScriptURL; lib.dom types it as a string.
  const url = types ? (types.createPolicy("sw", { createScriptURL: workerScript }).createScriptURL(WORKER) as string) : WORKER;
  navigator.serviceWorker.register(url, { scope: "/app/" }).catch((error: unknown) => console.warn("sw.js:", error));
}

/** Taji's window reopens on a fresh nonce through the main process's `recover()`; a phone or a tab reloads. */
const reopen = () => {
  const recover = (window as unknown as { taji?: { recover?: () => Promise<void> } }).taji?.recover;
  if (recover) void recover();
  else location.reload();
};

/** The root boundary: a render that throws outside a plugin's own boundary draws `Failed`, not an empty page. */
const contained = (tree: ReactNode) => (
  <StrictMode>
    <Contained fallback={(error) => <Failed error={error} act={{ label: "Reopen Taji", run: reopen }} />}>{tree}</Contained>
  </StrictMode>
);

/** Every page but `?gate=sound`: the window, the Agent's own window, a pane's mini-monitor, or `?gate=capture`. `entering` is `enter()`'s (`enter.ts`). */
export async function open(gate: string | null, entering: Promise<boolean>): Promise<void> {
  setSoundToken(wireToken);
  // The window's own contributions first, then every plugin the build found, before anything renders.
  register([builtin, ...plugins]);
  watchInput();
  registerWorker();
  const root = createRoot(document.getElementById("root") as HTMLElement);
  const query = new URLSearchParams(location.search);
  const view = query.get("view");
  // The ask is read before the address drops the query and hash. No nonce, or one the kernel would not honour: the window's
  // page has no way to reach the kernel and no way to ask for one, the phone's only its passkey. A reload lands here by design.
  readOpening();
  const opened = unbooted(location);
  // The nonce leaves no trace to reload from.
  history.replaceState(null, "", location.pathname);
  // The phone's door asks Face ID again for a by-hand act; the window's never does.
  const phone = opened.page !== "window";
  if (phone) askPasskey(stepUp);
  const draw = () => {
    connect(gate === "capture");
    // Not awaited: the frame draws before any read answers; a page naming providers reads `plugins` itself and redraws.
    void followPlugins();
    root.render(
      contained(
        <Realm>
          {/* `?gate=capture` answers `ui/capture` while the window is closed; the Agent's own window draws it alone, a mini-monitor its pane (`window/src/main.ts`). */}
          {gate === "capture" ? (
            <CapturePage />
          ) : view === "agent" ? (
            <AgentPage />
          ) : view === "monitor" ? (
            <Monitor />
          ) : (
            <>
              <Linked window={!phone}>
                <Shell />
              </Linked>
              <HomeHint />
              {phone && <StepUp />}
            </>
          )}
        </Realm>,
      ),
    );
  };
  // A phone's passkey buys its device token in place of a nonce.
  const entered = (token: string) => {
    // A reload of the typed code's page would ask for a code again; this phone now unlocks.
    if (location.pathname === "/app/pair") history.replaceState(null, "", "/app/");
    holdToken(token);
    void loadSettings().then(draw);
  };
  if (await entering) {
    forceWebGL(query.get("gl") === "1");
    draw();
  } else if (opened.page === "window") {
    root.render(<p className="empty">This page is no longer connected to Taji. To open Taji again, ask your agent to open it, or run taji ui in a terminal.</p>);
  } else {
    root.render(contained(<Realm>{opened.page === "pair" ? <Pair code={opened.code} entered={entered} /> : <Unlock entered={entered} />}</Realm>));
  }
}
