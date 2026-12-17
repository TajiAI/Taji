// The welcome's hero, drawn by the page (`ui/src/first/First.tsx`) on an unsealed vault and in a browser tab, and by the sheet's welcome (`ui/src/sheet/Welcome.tsx`) on a locked one.
import { useEffect, useRef, type ReactNode } from "react";
import { wantsWebGL } from "@taji/plugin";
import "@taji/kit/art/art.css";
import "./first.css";

/** `children`: the page's act under the purpose line (Get started); the sheet's welcome has its own. */
export function Lead({ children }: { children?: ReactNode }) {
  return (
    <div className="lead">
      <h1 data-eid="first.title">Welcome to the future of trading.</h1>
      <p className="hero-line" data-eid="welcome.purpose">
        <span>Taji is private by design.</span> Your keys are sealed on this device and sent only to the vendor they belong to.
      </p>
      {children}
    </div>
  );
}

/** The exchange animates without end: it runs only while `on`, not hidden behind the board. */
export function Art({ on }: { on: boolean }) {
  const art = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const slot = art.current;
    if (!on || !slot) return;
    let live = true;
    let mounted: { dispose(): void } | undefined;
    // three loads with the exchange, not with the page.
    void import("../art/exchange").then(({ mountExchange }) => {
      if (live) mounted = mountExchange(slot, wantsWebGL());
    });
    return () => {
      live = false;
      mounted?.dispose();
    };
  }, [on]);
  return <div className="hero-art" data-eid="first.art" ref={art} />;
}
