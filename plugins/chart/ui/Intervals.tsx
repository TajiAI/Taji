// A chart head's interval (`eid` its `w.<pane>.interval`): the last three starred intervals as quick buttons,
// then the menu (Add custom interval…, then seconds, minutes, hours and days, each
// section holding the user's own), its dialog, and the Change interval box a
// digit or comma typed on the desk opens on the focused chart (`DIGIT`). Custom and starred
// intervals are kept on this device.
import { Dialog } from "@base-ui/react/dialog";
import { Menu } from "@base-ui/react/menu";
import { Plus, Star, X } from "lucide-react";
import { useEffect, useRef, useState } from "react";
import { intervalWords, parseInterval } from "./gesture";
import Timeframe, { chooseTimeframe } from "./Timeframe";
import { keep as keepSetting, setting } from "@taji/plugin";
import Float from "@taji/kit/ui/Float";
import { Dropdown, Updown } from "@taji/kit/ui/Select";
import { Chevron } from "@taji/kit/shell/tbglyphs";
import { ActRow, Gap, Item } from "@taji/kit/ui/bar";

/** The menu in its order, the intervals Taji draws (no ticks or ranges). */
export const SECTIONS = [
  { label: "Seconds", units: "s", items: ["1s", "5s", "10s", "15s", "30s", "45s"] },
  { label: "Minutes", units: "m", items: ["1m", "2m", "3m", "5m", "10m", "15m", "30m", "45m"] },
  { label: "Hours", units: "h", items: ["1h", "2h", "3h", "4h"] },
  { label: "Days", units: "DWMY", items: ["D", "W", "M", "3M", "6M", "12M"] },
];
/** The Add dialog's units: its word, and the letter the grammar gives it. */
export const UNITS = [
  { word: "seconds", letter: "S" },
  { word: "minutes", letter: "" },
  { word: "hours", letter: "H" },
  { word: "days", letter: "D" },
  { word: "weeks", letter: "W" },
  { word: "months", letter: "M" },
];
const KEPT = "taji.intervals";
/** The head's starred intervals, the last starred; the others stay starred in the menu. */
const FAVOURITES_SHOWN = 3;
const MINUTES: Record<string, number> = { s: 1 / 60, m: 1, h: 60, D: 1440, W: 10_080, M: 43_200, Y: 525_600 };

/** An interval's length in minutes, months as 30 days: the order within a section. */
export function lengthOf(tf: string): number {
  const [, count = "", unit = ""] = /^(\d*)([smhDWMY])$/.exec(tf) ?? [];
  return Number(count || 1) * (MINUTES[unit] ?? 0);
}

/** A section's intervals: the stock ones, and the user's own whose unit is the section's, shortest first. */
export function sectionOf(units: string, items: string[], custom: string[]): string[] {
  const own = custom.filter((tf) => units.includes(tf.slice(-1)) && !items.includes(tf));
  return [...items, ...own].sort((a, b) => lengthOf(a) - lengthOf(b));
}

/** The user's own intervals, the starred ones, and the sections folded shut. */
type Kept = { custom: string[]; favourites: string[]; folded: string[] };

function readKept(): Kept {
  return { custom: [], favourites: [], folded: [], ...setting<Partial<Kept>>(KEPT, {}) };
}


export default function Intervals({ eid, chart, timeframe, disabled, onRefusal }: { eid: string; chart: string | null; timeframe: string | null; disabled: boolean; onRefusal: (said: string | null) => void }) {
  const [kept, setKept] = useState(readKept);
  const keep = (next: Kept) => {
    keepSetting(KEPT, next);
    setKept(next);
  };
  const toggle = (list: string[], tf: string) => (list.includes(tf) ? list.filter((one) => one !== tf) : [...list, tf]);
  const choose = async (tf: string) => {
    if (!chart || tf === timeframe) return;
    onRefusal(await chooseTimeframe(chart, tf));
  };
  const [adding, setAdding] = useState(false);

  /** Where a digit or comma typed on the desk lands (`DIGIT`, from the page's key listener), heard by the box. */
  const trigger = useRef<HTMLButtonElement>(null);

  const row = (tf: string) => {
    const starred = kept.favourites.includes(tf);
    return (
      <ActRow
        key={tf}
        pick={
          <Menu.RadioItem value={tf} className="tb-item" closeOnClick aria-label={intervalWords(tf)} onClick={() => void choose(tf)}>
            <span className="tb-label">{intervalWords(tf)}</span>
          </Menu.RadioItem>
        }
      >
        {kept.custom.includes(tf) && (
          <Menu.Item
            className="tb-act"
            data-slim
            aria-label={`Remove ${intervalWords(tf)}`}
            closeOnClick={false}
            onClick={() => keep({ ...kept, custom: kept.custom.filter((one) => one !== tf), favourites: kept.favourites.filter((one) => one !== tf) })}
          >
            <X size={18} strokeWidth={1.5} />
          </Menu.Item>
        )}
        <Menu.CheckboxItem className="tb-act" data-slim aria-label={`Favorite ${intervalWords(tf)}`} checked={starred} closeOnClick={false} onCheckedChange={() => keep({ ...kept, favourites: toggle(kept.favourites, tf) })}>
          <Star size={18} strokeWidth={1.5} fill={starred ? "currentColor" : "none"} />
        </Menu.CheckboxItem>
      </ActRow>
    );
  };

  return (
    <>
      {kept.favourites
        .slice(-FAVOURITES_SHOWN)
        .toSorted((a, b) => lengthOf(a) - lengthOf(b))
        .map((tf) => (
          <Item
            key={tf}
            className="tb-btn tb-text"
            data-eid={`${eid}.favorite`}
            aria-label={`${tf}, ${intervalWords(tf)}`}
            data-tip={intervalWords(tf)}
            data-tip-side="bottom"
            aria-pressed={tf === timeframe}
            disabled={disabled}
            onClick={() => void choose(tf)}
          >
            <span className="tb-value">{tf}</span>
          </Item>
        ))}
      <Menu.Root>
        <Item render={<Menu.Trigger />} ref={trigger} className="select" data-eid={eid} aria-label={timeframe === null ? "Change interval" : `Change interval, ${timeframe}`} data-tip="Change interval (type a digit or ,)" data-tip-side="bottom" disabled={disabled}>
          <span className="tb-value select-v">{timeframe}</span>
          <Updown />
        </Item>
        <Menu.Portal>
          {/* A list from the trigger's top to the window's foot, over the trigger. Fixed, so its glass, which
              reaches past the pane, does not grow the page at the foot (a wheel or a focus would then scroll it). */}
          <Menu.Positioner className="presets-layer" positionMethod="fixed" side="bottom" align="start" sideOffset={({ anchor }) => -anchor.height} collisionAvoidance={{ side: "none", align: "none" }}>
            <Menu.Popup className="tb-menu tb-list" data-eid={`${eid}.menu`} render={(props) => <Float {...props} />}>
              <div className="tb-scroll">
                <Menu.Item className="tb-item tb-add" data-eid={`${eid}.add`} onClick={() => setAdding(true)}>
                  <Plus size={28} strokeWidth={1.5} absoluteStrokeWidth />
                  <span className="tb-label">Add custom interval…</span>
                </Menu.Item>
                <Gap />
                <Menu.RadioGroup value={timeframe}>
                  {SECTIONS.map(({ label, units, items }, at) => {
                    const folded = kept.folded.includes(label);
                    return (
                      <Menu.Group key={label} aria-label={label}>
                        {at > 0 && (
                          <Gap />
                        )}
                        {/* The section title folds its section, the chevron saying which way. */}
                        <Menu.Item className="tb-head" data-slim aria-expanded={!folded} closeOnClick={false} onClick={() => keep({ ...kept, folded: toggle(kept.folded, label) })}>
                          {label}
                          <Chevron />
                        </Menu.Item>
                        {!folded && sectionOf(units, items, kept.custom).map(row)}
                      </Menu.Group>
                    );
                  })}
                </Menu.RadioGroup>
              </div>
            </Menu.Popup>
          </Menu.Positioner>
        </Menu.Portal>
      </Menu.Root>
      <AddInterval
        open={adding}
        onClose={() => setAdding(false)}
        onAdd={(tf) => {
          setAdding(false);
          if (!SECTIONS.some((one) => one.items.includes(tf))) keep({ ...kept, custom: [...new Set([...kept.custom, tf])] });
          void choose(tf);
        }}
      />
      <Timeframe eid={eid} chart={disabled ? null : chart} timeframe={timeframe} trigger={trigger} onRefusal={onRefusal} />
    </>
  );
}

/** The Add custom interval dialog: a unit and a count, Add enabled once they name an interval. */
function AddInterval({ open, onClose, onAdd }: { open: boolean; onClose: () => void; onAdd: (tf: string) => void }) {
  const [unit, setUnit] = useState("");
  const [count, setCount] = useState("");
  useEffect(() => {
    if (open) setCount("");
  }, [open]);
  const named = /^\d+$/.test(count) ? parseInterval(`${count}${unit}`) : null;
  return (
    <Dialog.Root open={open} onOpenChange={(now) => !now && onClose()}>
      <Dialog.Portal>
        <Dialog.Backdrop className="scrim" />
        <Dialog.Popup className="iv-add" render={(props) => <Float {...props} corner="--r-glass-dialog" drag />} data-eid="interval.add">
          <div className="dlg-head" data-drag>
            <Dialog.Title className="dlg-t">Add custom interval</Dialog.Title>
            <Dialog.Close className="dlg-x" aria-label="Close">
              <X size={18} strokeWidth={1.75} />
            </Dialog.Close>
          </div>
          <form
            onSubmit={(event) => {
              event.preventDefault();
              if (named) onAdd(named);
            }}
          >
            <div className="iv-body">
              <div className="iv-row">
                <span className="iv-k">Type</span>
                <Dropdown className="iv-pick" eid="interval.add.unit" label="Type" value={unit} options={UNITS.map((one) => ({ value: one.letter, label: one.word }))} onValueChange={setUnit} />
              </div>
              <label className="iv-row">
                <span className="iv-k">Interval</span>
                <input className="iv-field" data-eid="interval.add.count" inputMode="numeric" autoComplete="off" autoFocus value={count} onChange={(event) => setCount(event.target.value.replace(/\D/g, ""))} />
              </label>
            </div>
            <div className="iv-foot">
              <button type="button" className="iv-btn" onClick={onClose}>
                <span>Cancel</span>
              </button>
              <button type="submit" className="iv-btn iv-go" data-eid="interval.add.submit" disabled={!named}>
                <span>Add</span>
              </button>
            </div>
          </form>
        </Dialog.Popup>
      </Dialog.Portal>
    </Dialog.Root>
  );
}
