// A chat's `/ws/agent` frames folded into the transcript a component holds, for `<Chat>` and the working card alike: live
// frames once per animation frame, a replay (each connection's `open` to its `replayed`) aside, so what is drawn stays
// until the whole chat replaces it in one write.
import { agentFrames } from "@taji/plugin/host";
import { schedule } from "@taji/plugin";
import { EMPTY, fold, replayed, type Transcript } from "./transcript";

type Frame = [event: string, data: unknown];
const folded = (at: Transcript, frames: Frame[]) => frames.reduce((was, [event, data]) => fold(was, event, data), at);

/** Follows `session` until `signal` aborts. `hear` takes each frame first, at once; past `closed` it alone hears them. */
export function followChat(session: string, set: (change: (at: Transcript) => Transcript) => void, signal: AbortSignal, hear?: (event: string, data: unknown) => void): void {
  let frames: Frame[] = [];
  let aside = false;
  let ended = false;
  const flush = () => {
    if (signal.aborted || aside || !frames.length) return;
    const due = frames;
    frames = [];
    set((at) => folded(at, due));
  };
  agentFrames(
    session,
    (event, data) => {
      hear?.(event, data);
      if (ended || signal.aborted) return;
      if (event === "open") {
        flush();
        aside = true;
        frames = [];
        return;
      }
      if (event === "replayed") {
        const whole = folded(EMPTY, frames);
        frames = [];
        aside = false;
        return set((at) => replayed(at, whole));
      }
      frames.push([event, data]);
      if (event === "closed") {
        ended = true;
        // A chat gone by the reconnect is refused before any replay: what was drawn stays, its end said under it.
        aside = false;
      }
      // The last lane: a price is drawn before a word.
      if (!aside) schedule("indicator", flush);
    },
    signal,
  );
}
