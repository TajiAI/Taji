// One drawing that nothing lights: a dead end's.
import { useEffect, useRef } from "react";
import { wantsWebGL } from "./gl";
import type { Art, DRAWINGS } from "./art";
import "./art.css";

export default function ArtSlot({ drawing, eid }: { drawing: keyof typeof DRAWINGS; eid: string }) {
  const slot = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const box = slot.current;
    if (!box) return;
    let alive = true;
    let made: Art | null = null;
    // three loads with the drawing, not with the page.
    void import("./art")
      .then(({ artTokens, DRAWINGS, mountArt }) => mountArt(box, artTokens(box), { ...DRAWINGS[drawing], eid }, wantsWebGL()))
      .then((a) => {
        if (alive) made = a;
        else a?.dispose();
      });
    return () => {
      alive = false;
      made?.dispose();
    };
  }, [drawing, eid]);
  return <div className="art-slot" ref={slot} />;
}
