// What the last call said, in the composer's box after it ends: a card with its first line, and a dialog listing every
// line to read or copy. It lasts until dismissed, the next call or a reload; the conversation keeps every request and answer.
import { Dialog } from "@base-ui/react/dialog";
import { useState } from "react";
import { useCopyToClipboard } from "@/hooks/use-copy-to-clipboard";
import { Button } from "@taji/kit/liquikit/button";
import Act from "@taji/kit/ui/Act";
import Card from "@taji/kit/ui/Card";
import Float from "@taji/kit/ui/Float";
import { Close } from "@taji/kit/ui/IconAct";
import { useVoice } from "./VoiceLayer";
import type { Call } from "./voiceState";

const FIRST_MAX = 110;

const clock = (ms: number) => {
  const s = Math.max(0, Math.floor(ms / 1_000));
  return `${Math.floor(s / 60)}:${String(s % 60).padStart(2, "0")}`;
};
const lasted = (ms: number) => {
  const s = Math.round(ms / 1_000);
  return s < 60 ? `${s}s` : `${Math.floor(s / 60)}m ${s % 60}s`;
};

/** `[m:ss] You: …` and `Voice: …` by when each began; a cut reply ends in a hyphen. */
function linesOf(call: Call): string[] {
  return call.said
    .filter((one) => one.text.trim() !== "")
    .map((one) => `[${clock(one.at - call.at)}] ${one.role === "you" ? "You" : "Voice"}: ${one.text.trim()}${one.cut ? "-" : ""}`);
}

export default function VoiceCard() {
  const { state, shown, call } = useVoice();
  if (!shown || state.at !== "off" || call?.end == null || linesOf(call).length === 0) return null;
  return <Tile call={call} end={call.end} />;
}

function Tile({ call, end }: { call: Call; end: number }) {
  const { forget } = useVoice();
  const [open, setOpen] = useState(false);
  const lines = linesOf(call);
  const first = (call.said.find((one) => one.role === "you" && one.text.trim() !== "") ?? call.said.find((one) => one.text.trim() !== ""))!.text.trim();
  const time = new Date(call.wall).toLocaleTimeString("en-US", { hour12: false, hour: "2-digit", minute: "2-digit" });
  return (
    <Card className="vtc" data-eid="agent.voice.transcript" role="group" aria-label="Voice transcript">
      <div className="vtc-text">
        <p className="vtc-title">Voice transcript</p>
        <p className="vtc-meta">
          {time} · {lasted(end - call.at)}
        </p>
        <p className="vtc-first">{first.length > FIRST_MAX ? `${first.slice(0, FIRST_MAX - 1)}…` : first}</p>
      </div>
      <div className="vtc-acts">
        <Button size="small" variant="glass" type="button" data-eid="agent.voice.transcript.open" onClick={() => setOpen(true)}>
          Open
        </Button>
        <Button size="small" variant="glass" type="button" data-eid="agent.voice.transcript.dismiss" onClick={forget}>
          Dismiss
        </Button>
      </div>
      {open && <Transcript lines={lines} onClose={() => setOpen(false)} />}
    </Card>
  );
}

function Transcript({ lines, onClose }: { lines: string[]; onClose: () => void }) {
  const { isCopied, copyToClipboard } = useCopyToClipboard();
  return (
    <Dialog.Root open onOpenChange={(now) => !now && onClose()}>
      <Dialog.Portal>
        <Dialog.Backdrop className="scrim" />
        <Dialog.Popup className="vtx" data-eid="agent.voice.transcript.dialog" render={(props) => <Float {...props} corner="--r-glass-dialog" />}>
          <div className="vtx-top">
            <Dialog.Title className="vtx-title">Voice transcript</Dialog.Title>
            <Close eid="agent.voice.transcript.close" />
          </div>
          <ol className="vtx-lines" data-eid="agent.voice.transcript.lines">
            {lines.map((line, n) => (
              <li key={n}>{line}</li>
            ))}
          </ol>
          <Act className="vtx-copy" eid="agent.voice.transcript.copy" onClick={() => copyToClipboard(lines.join("\n"))}>
            {isCopied ? "Copied" : "Copy transcript"}
          </Act>
        </Dialog.Popup>
      </Dialog.Portal>
    </Dialog.Root>
  );
}
