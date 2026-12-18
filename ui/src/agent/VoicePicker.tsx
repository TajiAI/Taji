// The voice picker, Antigravity's: the title, the orb between the arrows, the voice's name, tone and dots, then Use. Each voice
// is heard from its own clips (`voiceSamples.ts`) at the kept volume. A dialog on `Float`, on the phone the kit's `PhoneSheet`; an outside click does not close it.
import { Dialog } from "@base-ui/react/dialog";
import { ChevronLeft, ChevronRight, type LucideIcon } from "lucide-react";
import { useEffect, useRef, useState, type KeyboardEvent } from "react";
import type { components } from "@taji/wire";
import { setting } from "@taji/plugin";
import { useCompact } from "@taji/kit/shell/compact";
import Act from "@taji/kit/ui/Act";
import Float from "@taji/kit/ui/Float";
import { Close } from "@taji/kit/ui/IconAct";
import PhoneSheet from "@taji/kit/ui/Sheet";
import { LiveOrb } from "../shell/Orb";
import { samples } from "./voiceSamples";
import "./picker.css";

type Preset = components["schemas"]["VoicePreset"];

const TITLE = "Choose Taji's voice";
/** After opening, the first clip waits this long: the dialog is in before the voice. */
const FIRST_MS = 250;
const ORB = 224;

export default function VoicePicker({
  provider,
  voices,
  kept,
  onUse,
  onClose,
}: {
  provider: { id: string; name: string };
  voices: Preset[];
  kept: string | null;
  onUse: (id: string) => void;
  onClose: () => void;
}) {
  const phone = useCompact() !== null;
  const [at, setAt] = useState(() => Math.max(0, voices.findIndex((one) => one.id === kept)));
  const voice = voices[at]!;
  const audio = useRef<HTMLAudioElement | null>(null);
  const timer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  // Each voice's next clip: a random one the first time, then the one after.
  const next = useRef(new Map<string, number>());
  const use = useRef<HTMLButtonElement>(null);

  const stop = () => {
    clearTimeout(timer.current);
    audio.current?.pause();
  };
  const play = (one: Preset) => {
    stop();
    const clips = samples(provider.id, one.id);
    if (clips.length === 0) return;
    const n = next.current.get(one.id) ?? Math.floor(Math.random() * clips.length);
    next.current.set(one.id, (n + 1) % clips.length);
    const clip = (audio.current ??= new Audio());
    clip.src = clips[n]!;
    clip.volume = setting<number>("voice.volume", 100) / 100;
    // A move before the clip starts interrupts its play(): that is the move, not a failure.
    clip.play().catch((e: unknown) => (e as Error).name !== "AbortError" && console.error("voice picker: the sample did not play", e));
  };
  // biome-ignore lint/correctness/useExhaustiveDependencies: the opening's clip, once; a move plays its own
  useEffect(() => {
    timer.current = setTimeout(() => play(voice), FIRST_MS);
    return stop;
  }, []);

  const move = (by: number) => {
    const to = Math.min(voices.length - 1, Math.max(0, at + by));
    if (to === at) return;
    setAt(to);
    play(voices[to]!);
  };
  const chosen = () => {
    stop();
    onUse(voice.id);
  };
  const closed = () => {
    stop();
    onClose();
  };
  const keys = (event: KeyboardEvent) => {
    const by = { ArrowLeft: -1, ArrowRight: 1 }[event.key];
    if (by !== undefined) move(by);
    else if (event.key === "Enter") chosen();
    else return;
    event.preventDefault();
  };

  const body = (
    <>
      <p className="vp-sub" data-eid="voice.picker.sub">
        AI-generated · {provider.name}
      </p>
      <div className="vp-stage">
        <Arrow label="Previous voice" eid="voice.picker.prev" icon={ChevronLeft} disabled={at === 0} onClick={() => move(-1)} />
        <LiveOrb size={ORB} live />
        <Arrow label="Next voice" eid="voice.picker.next" icon={ChevronRight} disabled={at === voices.length - 1} onClick={() => move(1)} />
      </div>
      <div className="vp-name" data-eid="voice.picker.name">
        {voice.name}
      </div>
      {voice.tone && (
        <div className="vp-tone" data-eid="voice.picker.tone">
          {voice.tone}
        </div>
      )}
      <div className="vp-dots" data-eid="voice.picker.dots" role="status">
        <span className="vp-said">
          {voice.name}, voice {at + 1} of {voices.length}
        </span>
        {voices.map((one, i) => (
          <i key={one.id} aria-hidden="true" data-on={i === at || undefined} />
        ))}
      </div>
      <Act variant="prominent" className="vp-use" eid="voice.picker.use" ref={use} autoFocus={phone} onClick={chosen}>
        Use {voice.name}
      </Act>
    </>
  );

  if (phone)
    return (
      <PhoneSheet open height="hug" onHeight={() => {}} onClose={closed} title={TITLE}>
        <div className="vpick" data-eid="voice.picker" onKeyDown={keys}>
          {body}
        </div>
      </PhoneSheet>
    );
  return (
    <Dialog.Root open onOpenChange={(now) => !now && closed()} disablePointerDismissal>
      <Dialog.Portal>
        <Dialog.Backdrop className="scrim" />
        <Dialog.Popup className="vpick" data-eid="voice.picker" initialFocus={use} onKeyDown={keys} render={(props) => <Float {...props} corner="--r-glass-dialog" />}>
          <Dialog.Title className="vp-title">{TITLE}</Dialog.Title>
          <Close eid="voice.picker.close" className="vp-close" />
          {body}
        </Dialog.Popup>
      </Dialog.Portal>
    </Dialog.Root>
  );
}

/** A plain chevron at the dialog's side, Antigravity's: no glass box, as IconAct's would draw. */
function Arrow({ label, eid, icon: Icon, disabled, onClick }: { label: string; eid: string; icon: LucideIcon; disabled: boolean; onClick: () => void }) {
  return (
    <button type="button" className="vp-arrow" aria-label={label} data-tip={label} data-eid={eid} disabled={disabled} onClick={onClick}>
      <Icon size={28} strokeWidth={1.5} aria-hidden="true" />
    </button>
  );
}
