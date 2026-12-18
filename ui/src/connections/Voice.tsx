// Settings' Voice mode: its own card of rows, each a name, a line under it and its control. Voice, the voice the provider in
// use speaks in, with Change; Provider, Off or the linked provider a call opens on; Speed, Microphone and Volume. All are the
// window's own (`voice.*`, kept with `keep`; the kernel reads none): no pick there unlinks a key. Beside Provider, Manage links
// a provider (its link sheet) or unlinks it (on a confirm). With none linked, one row with Link.
import { Popover } from "@base-ui/react/popover";
import { Volume2 } from "lucide-react";
import { useEffect, useRef, useState, useSyncExternalStore, type ReactNode } from "react";
import type { components } from "@taji/wire";
import { keep, onSettings, setting, useNode } from "@taji/plugin";
import Act from "@taji/kit/ui/Act";
import Segmented from "@taji/kit/ui/Segmented";
import { Dropdown } from "@taji/kit/ui/Select";
import "@taji/kit/chart/sheet.css";
import { PROVIDER_KEY, providerOf, useCalling } from "../agent/VoiceLayer";
import VoicePicker from "../agent/VoicePicker";
import type { FormsNode } from "../link/forms";
import { openLink, unlockAgain } from "../link/Sheet";
import { doorOf } from "./Channels";
import RowConfirm, { useConfirm } from "./Confirm";

type VoiceRow = components["schemas"]["VoiceProvider"];
/** A microphone as kept: matched by `id`, then by `label`, as a device id belongs to the page's origin, which moves with the port. */
type Mic = { id: string; label: string };

/** Speed's stops, as `voice.speed` keeps them: the call bar's slowest step below 1 and its first above (`voiceState.ts` `SPEEDS`). */
const SPEEDS = [
  { value: "0.75", label: "Slower" },
  { value: "1", label: "Normal" },
  { value: "1.25", label: "Faster" },
];

/** Voice mode's rows; nothing while the build has no voice provider or the link forms have not answered. */
export default function Voice() {
  const read = useNode<VoiceRow[]>("voice");
  const forms = useNode<FormsNode>("link/forms").data?.forms;
  const calling = useCalling();
  const provider = () => setting<string | null>(PROVIDER_KEY, null);
  const kept = useSyncExternalStore(onSettings, provider, provider);
  if (!forms) return null;
  const rows = read.data ?? [];
  if (read.error)
    return (
      <Setting name="Provider" eid="voice.set.provider" help={`Taji could not read its voice providers: ${read.error.message}`}>
        {null}
      </Setting>
    );
  if (rows.length === 0) return null;
  const first = rows.find((row) => row.state === "linked");
  if (!first) return <Unlinked rows={rows} forms={forms} />;
  const used = providerOf(rows, kept)!;
  // Off, the Voice row is the first linked provider's, the one an unset Provider opens on.
  const voiced = used === "off" ? first : used;
  return (
    <div className="vc-set" data-eid="voice.settings">
      <Setting name="Voice" eid="voice.set.voice" help={calling ? "Applies to the next call." : `The voice Taji speaks in. AI-generated, powered by ${voiced.name}.`}>
        <VoicePick provider={voiced} />
      </Setting>
      <Setting name="Provider" eid="voice.set.provider" help="Hears you and answers while voice is on.">
        <span className="vc-ctl">
          <ProviderPick rows={rows} used={used === "off" ? "off" : used.id} />
          <Manage rows={rows} forms={forms} />
        </span>
      </Setting>
      <Setting name="Speed" eid="voice.set.speed" help="How fast Taji speaks.">
        <Speed />
      </Setting>
      <Setting name="Microphone" eid="voice.set.microphone" help="Input device for voice mode.">
        <Microphone />
      </Setting>
      <Setting name="Volume" eid="voice.set.volume" help="How loud Taji's voice is.">
        <Volume />
      </Setting>
    </div>
  );
}

export function Setting({ name, eid, help, children }: { name: string; eid: string; help?: string; children: ReactNode }) {
  return (
    <div className="vc-row" data-eid={eid}>
      <span className="prov-id">
        <span className="prov-name">{name}</span>
        {help && <span className="prov-cap">{help}</span>}
      </span>
      {children}
    </div>
  );
}

/** No provider linked: the one row, with Link listing each provider this window can link, or Unlock while the vault is locked. */
function Unlinked({ rows, forms }: { rows: VoiceRow[]; forms: FormsNode["forms"] }) {
  if (rows.some((row) => row.state === "locked"))
    return (
      <Setting name="Provider" eid="voice.set.provider" help="Unlock your vault to talk to your agent.">
        <Act className="prov-link" eid="voice.set.provider.unlock" onClick={unlockAgain}>
          Unlock
        </Act>
      </Setting>
    );
  const doors = rows.flatMap((row) => {
    const door = doorOf("voice/link", "provider", row.id, forms);
    return door ? [{ value: door, label: row.name }] : [];
  });
  return (
    <Setting name="Provider" eid="voice.set.provider" help="No voice provider is linked. Link one to talk to your agent and hear it answer.">
      <Dropdown value="" options={doors} onValueChange={(door) => openLink(door)} face="Link" eid="voice.set.provider.link" label="Link a voice provider" />
    </Setting>
  );
}

/** Off and each provider, the one a call opens on picked, an unlinked one disabled; a pick only keeps `voice.provider`. */
function ProviderPick({ rows, used }: { rows: VoiceRow[]; used: string }) {
  const options = [
    { value: "off", label: "Off" },
    ...rows.map((row) => (row.state === "linked" ? { value: row.id, label: row.name } : { value: row.id, label: `${row.name} · Not linked`, disabled: true })),
  ];
  return <Dropdown value={used} options={options} onValueChange={(id) => keep(PROVIDER_KEY, id)} eid="voice.set.provider.pick" label="Voice provider" />;
}

/** Link or unlink each provider: Link <Name> opens its link sheet in place, Unlink <Name>… asks first, as its key leaves the
 *  vault. An unlink leaves `voice.provider`: `providerOf` falls back to the first linked. */
function Manage({ rows, forms }: { rows: VoiceRow[]; forms: FormsNode["forms"] }) {
  const [target, setTarget] = useState<VoiceRow | null>(null);
  const { asking, said, busy, open, go } = useConfirm({ route: "voice/unlink", body: { provider: target?.id }, node: "voice" });
  const anchor = useRef<HTMLSpanElement>(null);
  const door = (row: VoiceRow) => doorOf("voice/link", "provider", row.id, forms);
  const options = rows.flatMap((row) =>
    row.state === "linked" ? [{ value: row.id, label: `Unlink ${row.name}…` }] : row.state === "unlinked" && door(row) ? [{ value: row.id, label: `Link ${row.name}` }] : [],
  );
  const picked = (id: string) => {
    const row = rows.find((one) => one.id === id)!;
    if (row.state !== "linked") return openLink(door(row)!);
    setTarget(row);
    open(true);
  };
  return (
    <Popover.Root open={asking} onOpenChange={(next) => next || open(false)}>
      <span className="vc-ctl" role="group" ref={anchor}>
        <Dropdown value="" options={options} onValueChange={picked} face="Manage" eid="voice.set.provider.manage" label="Manage voice providers" />
      </span>
      <RowConfirm anchor={anchor} title={`Unlink ${target?.name}?`} words={said ?? "Its key leaves your vault."} act="Unlink" eid="voice.unlink" busy={busy} onAct={() => void go()} />
    </Popover.Root>
  );
}

/** The kept voice's name, or the provider's default (its first), and Change, which opens the picker. */
function VoicePick({ provider }: { provider: VoiceRow }) {
  const key = `voice.${provider.id}.voice`;
  const kept = useSyncExternalStore(onSettings, () => setting<string | null>(key, null));
  const [open, setOpen] = useState(false);
  if (provider.voices.length === 0) return null;
  return (
    <span className="vc-ctl">
      <span className="vc-value" data-eid="voice.set.voice.name">
        {(provider.voices.find((one) => one.id === kept) ?? provider.voices[0]!).name}
      </span>
      <Act className="prov-link" eid="voice.set.voice.change" onClick={() => setOpen(true)}>
        Change
      </Act>
      {open && (
        <VoicePicker
          provider={provider}
          voices={provider.voices}
          kept={kept}
          onUse={(id) => {
            keep(key, id);
            setOpen(false);
          }}
          onClose={() => setOpen(false)}
        />
      )}
    </span>
  );
}

/** Slower, Normal and Faster, kept as `voice.speed`, which a call takes at its start; the playback stretches it, so every provider has it. */
function Speed() {
  const kept = useSyncExternalStore(onSettings, () => setting<number>("voice.speed", 1));
  return (
    <Segmented
      options={SPEEDS}
      value={SPEEDS.find((one) => Number(one.value) === kept)?.value ?? null}
      onValueChange={(value) => keep("voice.speed", Number(value))}
      aria-label="Voice speed"
      eid="voice.set.speed.pick"
    />
  );
}

/** The inputs `devices` lists, a repeated label numbered. Chrome's `default` and `communications` entries stand for the
 *  system's own picks, which System default is; an entry with no id is one the page may not see yet. */
function inputs(devices: MediaDeviceInfo[]): Mic[] {
  const shown = devices
    .filter((one) => one.kind === "audioinput" && !["", "default", "communications"].includes(one.deviceId))
    .map((one) => ({ id: one.deviceId, label: one.label || "Microphone" }));
  return shown.map((one) => {
    const same = shown.filter((other) => other.label === one.label);
    return same.length > 1 ? { ...one, label: `${one.label} ${same.indexOf(one) + 1}` } : one;
  });
}

type Listed = { mics: Mic[]; bare: boolean };
/** The inputs, and whether any is unnamed (`bare`). */
const listInputs = (): Promise<Listed> =>
  navigator.mediaDevices.enumerateDevices().then((devices) => ({ mics: inputs(devices), bare: devices.some((one) => one.kind === "audioinput" && one.label === "") }));

/** System default, then each input. A device is named only once the microphone was granted: the first open with an
 *  unnamed one asks for it once, stops it and lists again. */
function Microphone() {
  const kept = useSyncExternalStore(onSettings, () => setting<Mic | null>("voice.microphone", null));
  const [listed, setListed] = useState<Listed>({ mics: [], bare: false });
  const asked = useRef(false);
  const list = () => listInputs().then(setListed);
  useEffect(() => void listInputs().then(setListed), []);
  const opened = (open: boolean) => {
    if (!open || !listed.bare || asked.current) return;
    asked.current = true;
    void navigator.mediaDevices
      .getUserMedia({ audio: true })
      .then((stream) => stream.getTracks().forEach((track) => track.stop()))
      .then(list, (e: unknown) => console.error("voice: the microphone was not granted, so its devices stay unnamed", e));
  };
  const { mics } = listed;
  const picked = mics.find((one) => one.id === kept?.id) ?? mics.find((one) => one.label === kept?.label);
  return (
    <Dropdown
      value={picked?.id ?? ""}
      options={[{ value: "", label: "System default" }, ...mics.map((one) => ({ value: one.id, label: one.label }))]}
      onValueChange={(id) => keep("voice.microphone", mics.find((one) => one.id === id) ?? null)}
      onOpenChange={opened}
      eid="voice.set.microphone.pick"
      label="Microphone"
    />
  );
}

/** The Execution sound's volume control (`ChartSettings.tsx`), 0 to 100, with its percentage. */
function Volume() {
  const volume = useSyncExternalStore(onSettings, () => setting<number>("voice.volume", 100));
  return (
    <span className="sh-vol vc-ctl">
      <Volume2 size={18} strokeWidth={1.5} aria-hidden="true" />
      <input
        type="range"
        className="sh-range"
        aria-label="Voice volume"
        aria-valuetext={`${volume}%`}
        data-eid="voice.set.volume.range"
        min={0}
        max={100}
        value={volume}
        onChange={(event) => keep("voice.volume", Number(event.target.value))}
      />
      <span className="vc-pct">{volume}%</span>
    </span>
  );
}
