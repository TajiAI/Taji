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

/** A click's focus draws no ring, nor the focus a closing menu hands back after one (`base.css`, the one focus rule). */
export function watchInput(): void {
  addEventListener("pointerdown", () => (document.documentElement.dataset.input = "pointer"), true);
  addEventListener("keydown", () => delete document.documentElement.dataset.input, true);
}
