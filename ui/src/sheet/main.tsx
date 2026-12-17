// The link sheet's own entry, `/app/sheet/?n=<nonce>&form=<form>[&target=<t>][&again=1]`: its nonce buys the `sheet`
// token, which posts the verbs that put a secret in, make, type or void the backup password, or widen what Taji may
// reach (`wire/routes.rs`). No plugin code runs in this realm: nothing here registers one or imports a plugin's path
// (`ui/src/boundaries.test.ts`): the realm rule holds for this entry; on a phone the page draws the same forms itself
// (`sheet/Forms.tsx`, loaded by `link/Sheet.tsx`). In Taji's window it is a view over the page's pane, or over the first run's stage
// for `form=welcome` and `form=seal` (`window/src/sheet.ts`), whose preload names `taji.close` and `taji.ready`: the view shows
// and takes the keys only once its form has drawn on its first reads. Alone (a tab, a walk, a scene) it draws a pane of
// its own. `&gl=1` draws on WebGL, read by `boot()` as the page's entry reads it.
import { queryClient } from "@taji/plugin/window";
import { CSPProvider } from "@base-ui/react/csp-provider";
import { QueryClientProvider } from "@tanstack/react-query";
import { MotionConfig } from "motion/react";
import { StrictMode, useEffect, type ReactNode } from "react";
import { createRoot } from "react-dom/client";
import "../sheets";
import { boot, connect, Contained } from "@taji/plugin/host";
import { setBrokerageMarks } from "@taji/kit/book/AccountFace";
import Failed from "../failed";
import { MARKS } from "../marks";
import { followPlugins } from "../link/providers";
import Forms, { ready } from "./Forms";

setBrokerageMarks(MARKS);

const query = new URLSearchParams(location.search);
const asked = { form: query.get("form") ?? "", target: query.get("target"), again: query.get("again") === "1" };
const view = (window as unknown as { taji?: { close?: unknown; ready?: () => Promise<void> } }).taji;
const inView = typeof view?.close === "function";
if (inView) document.documentElement.classList.add("sheet-view");
addEventListener("pointerdown", () => (document.documentElement.dataset.input = "pointer"), true);
addEventListener("keydown", () => delete document.documentElement.dataset.input, true);

/** Tells the window the view's page has drawn, after its children's own effects (a field's focus) have run. */
function Drawn({ children }: { children: ReactNode }) {
  useEffect(() => void view?.ready?.(), []);
  return children;
}

/** A throw closes the view (or reloads a tab): a reload of the view's page has no nonce left, and `recover()` would reopen the whole window. */
const leave = () => (inView ? void (view as { close: () => unknown }).close() : location.reload());
const contained = (tree: ReactNode) => (
  <StrictMode>
    <Contained fallback={(error) => <Failed error={error} act={{ label: inView ? "Close" : "Reload", run: leave }} />}>{tree}</Contained>
  </StrictMode>
);

const root = createRoot(document.getElementById("root") as HTMLElement);
if (await boot()) {
  connect();
  await Promise.all([followPlugins(), ready(asked.form)]);
  root.render(
    contained(
      <CSPProvider disableStyleElements>
        <QueryClientProvider client={queryClient}>
          <MotionConfig reducedMotion="user">
            <Drawn>
              <Forms asked={asked} />
            </Drawn>
          </MotionConfig>
        </QueryClientProvider>
      </CSPProvider>,
    ),
  );
} else {
  root.render(
    <Drawn>
      <p className="empty">Taji restarted: open the form again.</p>
    </Drawn>,
  );
}
