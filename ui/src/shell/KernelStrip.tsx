// The readout right of the orb in the window's foot row: while the desk's agent works, what the newest frame says it is
// doing, shimmering; idle, nothing. The fold is `strip.ts`; placement is CSS anchors on the orb (`kernel-strip.css`).
import { onFrame, read, whenSeen } from "@taji/plugin";
import { queryClient } from "@taji/plugin/window";
import { useEffect, useState } from "react";
import { useChat } from "../agent/Chat";
import { useTurn } from "../agent/takeaway/Thread";
import { said } from "./strip";
import "./kernel-strip.css";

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
  const [readout, setReadout] = useState("");
  useEffect(() => {
    // One frame at a time in frame order, so an older node's read never lands over a newer word.
    let chain = Promise.resolve();
    return onFrame((event, { path, seq }) => {
      if (event !== "changed" || !path) return;
      chain = chain.then(async () => {
        const word = await hear(path, seq).catch(() => null);
        if (word !== null) setReadout(word);
      });
    });
  }, []);
  const { deskId } = useChat();
  return deskId ? <Readout deskId={deskId} readout={readout} /> : null;
}

function Readout({ deskId, readout }: { deskId: string; readout: string }) {
  if (!useTurn(deskId).live) return null;
  return (
    <p className="kernel-readout" role="status" aria-label="What your agent is doing" data-eid="prompt.readout">
      {readout}
    </p>
  );
}
