import { Suspense, useState, type ReactNode } from "react";
import { Button } from "@taji/kit/liquikit/button";
import { Contained } from "@taji/plugin/host";

/** What threw, and the one act that recovers: the root boundary's screen (`app.tsx`, `sheet/main.tsx`), or `what` a pane's. */
export default function Failed({ error, act, what = "Taji's page" }: { error: Error; act: { label: string; run: () => void }; what?: string }) {
  return (
    <div className="empty" role="alert" data-eid="root.failed">
      <p>{what} hit an error.</p>
      <p>{error.message}</p>
      <Button type="button" onClick={act.run}>
        {act.label}
      </Button>
    </div>
  );
}

/** A pane's, page's or the phone book's body contained: a throw draws `Failed` over it, and Reload pane mounts it afresh; a body still loading (`late`) says so under the pane's head, marked `data-pending` for a capture to wait on. Key it by what it holds. */
export function Reloadable({ children }: { children: ReactNode }) {
  const [mounts, setMounts] = useState(0);
  return (
    <Contained key={mounts} fallback={(error) => <Failed what="This pane" error={error} act={{ label: "Reload pane", run: () => setMounts(mounts + 1) }} />}>
      <Suspense
        fallback={
          <p className="pending-line" role="status" data-pending>
            Loading…
          </p>
        }
      >
        {children}
      </Suspense>
    </Contained>
  );
}
