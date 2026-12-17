// The kernel strip in the window's foot row: KERNEL and its five segments left of the orb, the newest frame's lit; its
// readout right of the orb, shimmering while the desk's agent works. The fold is `strip.ts`; placement is CSS anchors on
// the orb (`kernel-strip.css`).
import { onFrame, read, whenSeen } from "@taji/plugin";
import { queryClient } from "@taji/plugin/window";
import { useEffect, useState } from "react";
import { useChat } from "../agent/Chat";
import { useTurn } from "../agent/takeaway/Thread";
import { HOLD_MS, heard, type Held, QUIET, type Segment, said, strip } from "./strip";
import "./kernel-strip.css";

const SEGMENTS: Segment[] = ["data", "keys", "figures", "tests", "orders"];

/** The node at `path` from the store, read where nothing holds it; once the frame's rereads landed, so never older. */
const node = (path: string) => queryClient.fetchQuery({ queryKey: ["read", path], queryFn: ({ signal }) => read(path, signal) });

/** What the frame at `path` says once the nodes the fold reads for it are in the store. */
async function hear(path: string, seq: number | undefined) {
  const asks: string[] = [];
  said(path, (one) => void asks.push(one));
  if (!asks.length) return null;
  if (seq !== undefined) await whenSeen(seq);
  const nodes = new Map(await Promise.all(asks.map(async (one) => [one, await node(one).catch(() => undefined)] as const)));
  return said(path, (one) => nodes.get(one));
}

export default function KernelStrip() {
  const [held, setHeld] = useState<Held>(QUIET);
  const [now, setNow] = useState(() => performance.now());
  useEffect(() => {
    // One frame at a time in frame order, so an older node's read never lands over a newer word.
    let chain = Promise.resolve();
    return onFrame((event, { path, seq }) => {
      if (event !== "changed" || !path) return;
      chain = chain.then(async () => {
        const word = await hear(path, seq).catch(() => null);
        const at = performance.now();
        setNow(at);
        setHeld((was) => heard(was, word, at));
      });
    });
  }, []);
  // Drawn again when the hold lapses, the segment then unlit.
  useEffect(() => {
    const left = held.at + HOLD_MS - performance.now();
    if (!(left > 0)) return;
    const timer = setTimeout(() => setNow(performance.now()), left);
    return () => clearTimeout(timer);
  }, [held]);
  const { deskId } = useChat();
  return deskId ? <Drawn deskId={deskId} held={held} now={now} /> : null;
}

function Drawn({ deskId, held, now }: { deskId: string; held: Held; now: number }) {
  const shown = strip(held, now, useTurn(deskId).live);
  return (
    <>
      <div className="kernel-strip" role="group" aria-label="Kernel" data-eid="prompt.strip">
        <b>KERNEL</b>
        {SEGMENTS.map((one) => (
          <span key={one} data-lit={one === shown.lit || undefined}>
            {one}
          </span>
        ))}
      </div>
      <p className="kernel-readout" role="status" aria-label="Kernel readout" data-eid="prompt.readout" data-busy={shown.busy || undefined}>
        {shown.readout}
      </p>
    </>
  );
}
