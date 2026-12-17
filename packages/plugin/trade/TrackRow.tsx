import { tipKeys } from "@taji/kit/shell/keymap";
import Segmented from "@taji/kit/ui/Segmented";
import { usePicked } from "@taji/kit/ui/picked";
import { trackPick, type Anchor, type TrackChip } from "./track";
import "./track.css";

/** The ticket's `Bid | Mid | Ask | Off` choice and, where the price holds, why. Nothing on a draft that does not track. */
export default function TrackRow({ chips, held, edit, eid }: { chips: TrackChip[]; held: string | null; edit: (patch: { track: Anchor | null }) => unknown; eid: string }) {
  const [picked, pick] = usePicked(chips.find((chip) => chip.on)?.value ?? "off", (next) => trackPick(next, edit));
  if (chips.length === 0) return null;
  return (
    <div className="trk">
      <span className="trk-label" data-tip="Follow the live quote until Send" {...tipKeys("track")}>
        Track
      </span>
      <Segmented aria-label="Track the quote" eid={eid} value={picked} onValueChange={pick} options={[...chips.map((chip) => ({ value: chip.value, label: chip.label })), { value: "off", label: "Off" }]} />
      {/* Mounted while the row is: a status region added with its text is not announced. */}
      <span className="trk-held" role="status">
        {held}
      </span>
    </div>
  );
}
