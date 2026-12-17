// Connections' Voice: every voice provider `GET /read/voice` lists, as provider rows. Linking is the link sheet's (each
// provider's served form, seated on `voice/link`); the switch unlinks. The page takes no secret. Once one is linked, the
// window's own voice settings follow under them (`voice.*`, kept with `keep`; the kernel reads none): the first linked
// provider's voice, the microphone and the volume.
import { createColumnHelper } from "@tanstack/react-table";
import { Volume2 } from "lucide-react";
import { useEffect, useRef, useState, useSyncExternalStore, type ReactNode } from "react";
import type { components } from "@taji/wire";
import { keep, onSettings, setting, useNode } from "@taji/plugin";
import Act from "@taji/kit/ui/Act";
import { Dropdown } from "@taji/kit/ui/Select";
import Switch from "@taji/kit/ui/Switch";
import Table, { features } from "@taji/kit/table/Table";
import Card from "@taji/kit/ui/Card";
import "@taji/kit/chart/sheet.css";
import { useCalling } from "../agent/VoiceLayer";
import VoicePicker from "../agent/VoicePicker";
import type { FormsNode } from "../link/forms";
import { openLink, unlockAgain } from "../link/Sheet";
import { doorOf, RowName } from "./Channels";
import { OffSwitch } from "./Confirm";
import RowState from "./RowState";

type VoiceRow = components["schemas"]["VoiceProvider"];
type Shown = { row: VoiceRow; door: string | null };
/** A microphone as kept: matched by `id`, then by `label`, as a device id belongs to the page's origin, which moves with the port. */
type Mic = { id: string; label: string };

const CAPTION = { unlinked: "Talk to your agent and hear it answer", locked: "Unlock your vault to talk", linked: "Turn voice on in the composer" } as const;

const col = createColumnHelper<typeof features, Shown>();
const columns = col.columns([
  col.display({
    id: "name",
    header: "",
    cell: (c) => {
      const { row } = c.row.original;
      return <RowName mark={null} name={row.name} eid={`voice.${row.id}`} caption={CAPTION[row.state]} error={row.state === "linked" ? row.error : null} />;
    },
  }),
  col.display({
    id: "link",
    header: "",
    cell: (c) => <VoiceLink {...c.row.original} />,
  }),
]);

/** The Voice card and its hint; nothing while the build has no voice provider or the link forms have not answered. */
export default function Voice({ board }: { board: boolean }) {
  const read = useNode<VoiceRow[]>("voice");
  const forms = useNode<FormsNode>("link/forms").data?.forms;
  const calling = useCalling();
  if (!forms) return null;
  const rows = (read.data ?? [])
    .map((row) => ({ row, door: doorOf("voice/link", "provider", row.id, forms) }))
    // The first run's board names no terminal.
    .filter((one) => !board || one.door !== null);
  if (!read.error && rows.length === 0) return null;
  const linked = rows.find((one) => one.row.state === "linked")?.row;
  return (
    <>
      <Card>
        <div className="arms" data-eid="voice.list">
          <Table
            columns={columns}
            rows={rows}
            rowKey={(one) => one.row.id}
            empty={read.error ? `Taji could not read its voice providers: ${read.error.message}` : ""}
            group={() => "Voice"}
            onRow={({ row, door }) => (row.state === "locked" ? unlockAgain() : openLink(door!))}
            picks={({ row, door }) => row.state === "locked" || door !== null}
            rowProps={({ row }) => ({ className: "prov", "data-eid": `voice.${row.id}` })}
          />
        </div>
        {/* Not table rows: their controls would narrow the providers' names to the card's width less theirs. */}
        {linked && (
          <div className="vc-set" data-eid="voice.settings">
            <Setting name="Voice" eid="voice.set.voice" help={calling ? "Applies to the next call." : `The voice Taji speaks in. AI-generated, from ${linked.name}.`}>
              <VoicePick provider={linked} />
            </Setting>
            <Setting name="Microphone" eid="voice.set.microphone">
              <Microphone />
            </Setting>
            <Setting name="Volume" eid="voice.set.volume">
              <Volume />
            </Setting>
          </div>
        )}
      </Card>
      <div className="hint" data-eid="voice.hint">
        While voice is on the microphone is open, and what it hears goes to the first linked provider here.
      </div>
    </>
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

function VoiceLink({ row, door }: Shown) {
  if (row.state === "locked") return <RowState state="locked" />;
  const eid = `voice.${row.id}.link`;
  // A click on the switch is not a pick of the row.
  const keep = { onClick: (event: { stopPropagation: () => void }) => event.stopPropagation() };
  return (
    <span className="prov-sw" {...keep}>
      {row.state === "unlinked" ? (
        <Switch eid={eid} label={`Link ${row.name}`} on={false} disabled={door ? undefined : ""} onValueChange={(next) => next && door && openLink(door)} />
      ) : (
        <OffSwitch eid={eid} label={`Unlink ${row.name}`} title={`Unlink ${row.name}?`} words="Its key leaves your vault." act="Unlink" ask="voice.unlink" route="voice/unlink" body={{ provider: row.id }} node="voice" />
      )}
    </span>
  );
}

/** The kept voice's name, or Not set, and Change, which opens the picker. */
function VoicePick({ provider }: { provider: VoiceRow }) {
  const key = `voice.${provider.id}.voice`;
  const kept = useSyncExternalStore(onSettings, () => setting<string | null>(key, null));
  const [open, setOpen] = useState(false);
  return (
    <span className="vc-ctl">
      <span className="vc-value" data-eid="voice.set.voice.name">
        {provider.voices.find((one) => one.id === kept)?.name ?? "Not set"}
      </span>
      <Act className="prov-link" eid="voice.set.voice.change" onClick={() => setOpen(true)}>
        Change
      </Act>
      {open && (
        <VoicePicker
          provider={provider}
          voices={provider.voices}
          kept={kept}
          first={false}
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
