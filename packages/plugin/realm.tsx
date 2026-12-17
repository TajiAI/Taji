// What every realm a surface renders in holds, the window's root and a framed pane's alike: the providers and the
// input watch.
import { CSPProvider } from "@base-ui/react/csp-provider";
import { QueryClientProvider } from "@tanstack/react-query";
import { MotionConfig } from "motion/react";
import type { ReactNode } from "react";
import { queryClient } from "./state/store";

export function Realm({ children }: { children: ReactNode }) {
  return (
    // The CSP admits no inline <style>: base.css carries the one Base UI would inject.
    <CSPProvider disableStyleElements>
      <QueryClientProvider client={queryClient}>
        <MotionConfig reducedMotion="user">{children}</MotionConfig>
      </QueryClientProvider>
    </CSPProvider>
  );
}

/** A click's focus draws no ring, nor the focus a closing menu hands back after one (`base.css`, the one focus rule):
 *  `html[data-input="pointer"]` from a pointer press to a key, and `data-pointer-focus` on what is focused meanwhile,
 *  which the ring rule keys on, since a rule keyed on the root alone restyles the whole document at each switch. */
export function watchInput(): void {
  const root = document.documentElement;
  const mark = (el: EventTarget | null, on: boolean) => el instanceof Element && el.toggleAttribute("data-pointer-focus", on);
  addEventListener("pointerdown", () => {
    root.dataset.input = "pointer";
    mark(document.activeElement, true);
  }, true);
  addEventListener("focusin", (event) => mark(event.target, root.dataset.input === "pointer"), true);
  addEventListener("focusout", (event) => mark(event.target, false), true);
  addEventListener("keydown", () => {
    delete root.dataset.input;
    mark(document.activeElement, false);
  }, true);
}
