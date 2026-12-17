// The app's one switch: liquikit's glass Switch as liquikit's Lumen demo wears it (`switch.css`); its lens shows only while pressed or dragged.
import { Switch as Glass } from "../liquikit/switch";
import "./switch.css";

// Lumen's 74:28 track. Upstream's knob is a 2:1 pill of the track's height less its inset (28x14 here), so a track much
// narrower than this has no travel: at 36x20 on and off look the same.
const W = 46;
const H = 18;

export default function Switch({
  on,
  label,
  caption,
  eid,
  disabled,
  onValueChange,
}: {
  on: boolean;
  /** What turning it on does: the accessible name, and the words beside the track when `caption`. */
  label: string;
  caption?: boolean;
  eid: string;
  /** Why it cannot be switched now; set, the switch is still, stays focusable and says why on hover or focus (`data-tip` on the control, `aria-disabled` rather than `disabled`, which no key reaches). */
  disabled?: string;
  onValueChange: (next: boolean) => void;
}) {
  const refused = disabled !== undefined;
  const track = (
    <Glass
      width={W}
      height={H}
      data-eid={eid}
      aria-label={label}
      checked={on}
      readOnly={refused}
      aria-disabled={refused || undefined}
      data-tip={disabled}
      onCheckedChange={onValueChange}
    />
  );
  return caption ? (
    <label className="sw" data-tip={disabled}>
      {track}
      <span>{label}</span>
    </label>
  ) : (
    <span className="sw">{track}</span>
  );
}
