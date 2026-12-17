// The shortcuts sheet, Linear's ⌘/ panel: every first-party key (`SHORTCUTS`) by group, each action's words and chips.
// Non-modal, docked where the link sheet docks: the page stays live beside it, so a key can be tried while it is open.
// A command row's chord is a button that records the next chord into `taji.keys` (`keymap.ts`), the sheet the one place
// in the window that writes it.
import { Dialog } from "@base-ui/react/dialog";
import { RotateCcw, Search } from "lucide-react";
import { Fragment, useEffect, useMemo, useRef, useState, useSyncExternalStore } from "react";
import { keep, onSettings, setting } from "@taji/plugin";
import { Button } from "@taji/kit/liquikit/button";
import { GlassPane } from "@taji/kit/liquikit/glass";
import { broken, canonical, changeable, check, defaultKeys, keyChips, keysOf, keyText, mac, pressed, useKeymap, type Overrides } from "@taji/kit/shell/keymap";
import { SHORTCUTS, type Chord, type Group, type ShortcutId } from "@taji/kit/shell/shortcuts";
import { SHEET_GLASS } from "@taji/kit/ui/Float";
import IconAct, { Close } from "@taji/kit/ui/IconAct";
import Said, { useSaid } from "@taji/kit/ui/Said";
import "../link/sheet.css";
import "./shortcut-sheet.css";
import Act from "@taji/kit/ui/Act";

let open = false;
const heard = new Set<() => void>();
const put = (now: boolean) => {
  open = now;
  heard.forEach((hear) => hear());
};
const onOpen = (hear: () => void) => {
  heard.add(hear);
  return () => void heard.delete(hear);
};
/** ⌘/ and `?`: the sheet open, or closed again. */
export const toggleShortcuts = () => put(!open);

const GROUPS: Group[] = ["Window", "Layout", "Chart", "Drawing", "Trading", "Watchlist", "Agent"];
const KEYS = "taji.keys";
/** What the sheet opens on: the keys most worth knowing; a search, "Changed" or Show all lists every row. */
const COMMON = new Set<ShortcutId>(["prompt", "search", "symbol", "interval", "indicators", "alert", "ticket", "bar", "splitRight", "shortcuts"]);

/** The groups holding an action whose words take `query` (and, given `only`, one of whose rows it keeps), each action once
 *  with each row's live chord ("Change interval": 1–9 or ,); a row the user cleared has null. */
export function sections(query: string, only?: (id: ShortcutId) => boolean, held?: Overrides): { group: Group; rows: [label: string, keys: [id: ShortcutId, keys: string | null][]][] }[] {
  const words = query.trim().toLowerCase();
  return GROUPS.map((group) => {
    const rows = new Map<string, [ShortcutId, string | null][]>();
    for (const id of Object.keys(SHORTCUTS) as ShortcutId[]) {
      const row = SHORTCUTS[id];
      if (row.group !== group || !row.label.toLowerCase().includes(words)) continue;
      rows.set(row.label, [...(rows.get(row.label) ?? []), [id, keysOf(id, held)]]);
    }
    return { group, rows: [...rows].filter(([, keys]) => !only || keys.some(([id]) => only(id))) };
  }).filter((one) => one.rows.length > 0);
}

/** A `taji.keys` value as an object; anything else reads as no entries. */
const entriesOf = (map: unknown): Record<string, unknown> => (map && typeof map === "object" && !Array.isArray(map) ? (map as Record<string, unknown>) : {});
const stored = () => entriesOf(setting<unknown>(KEYS, null));

/** Keeps `taji.keys` with each change: a chord, null for no key, undefined (or the row's default) for no entry; no entries is null. */
function save(changes: Record<string, string | null | undefined>) {
  const next = { ...stored() };
  for (const [id, keys] of Object.entries(changes)) {
    if (keys === undefined || (Object.hasOwn(SHORTCUTS, id) && keys === defaultKeys(id as ShortcutId))) delete next[id];
    else next[id] = keys;
  }
  keep(KEYS, Object.keys(next).length > 0 ? next : null);
}

/** The chord pressed in the table's form: off a Mac the command key is Ctrl, which the table writes ⌘. */
function recorded(event: KeyboardEvent): Chord {
  const chord = pressed(event);
  return mac() ? chord : { ...chord, meta: chord.ctrl, ctrl: false };
}

const LONE = ["Shift", "Meta", "Alt", "Control"];

type Note = { id: ShortcutId; refused: string } | { id: ShortcutId; clash: ShortcutId; keys: string };

export default function ShortcutSheet() {
  const shown = useSyncExternalStore(onOpen, () => open);
  return (
    <Dialog.Root open={shown} onOpenChange={put} modal={false}>
      <Dialog.Portal>
        <Dialog.Popup
          className="lsheet kss"
          data-eid="shortcuts"
          render={(given) => <GlassPane {...given} {...SHEET_GLASS} radius={parseFloat(getComputedStyle(document.documentElement).getPropertyValue("--r-glass-dialog"))} />}
        >
          <Sheet />
        </Dialog.Popup>
      </Dialog.Portal>
    </Dialog.Root>
  );
}

/** The sheet's body, mounted while it is open: a recording and its window listener end with it. */
function Sheet() {
  const [query, setQuery] = useState("");
  const [onlyChanged, setOnlyChanged] = useState(false);
  const [all, setAll] = useState(false);
  const [recording, setRecording] = useState<ShortcutId | null>(null);
  const [note, setNote] = useState<Note | null>(null);
  const [said, say] = useSaid();
  const find = useRef<HTMLInputElement>(null);
  const held = useKeymap();
  const kept = useSyncExternalStore(onSettings, () => setting<unknown>(KEYS, null));
  const entries = useMemo(() => entriesOf(kept), [kept]);
  const ids = Object.keys(entries);
  const filtered = onlyChanged && ids.length > 0;
  const brief = !all && !filtered && !query.trim();
  const found = useMemo(() => sections(query, filtered ? (id) => Object.hasOwn(entries, id) : brief ? (id) => COMMON.has(id) : undefined, held), [query, filtered, brief, entries, held]);
  const errors = broken();
  const stray = ids.filter((id) => !Object.hasOwn(SHORTCUTS, id));

  // While recording, the window's own handlers never see a key: this listener is the first on the way down.
  useEffect(() => {
    if (!recording) return;
    const take = (event: KeyboardEvent) => {
      event.preventDefault();
      event.stopPropagation();
      if (LONE.includes(event.key)) return;
      if (event.key === "Escape" && !event.metaKey && !event.ctrlKey && !event.altKey && !event.shiftKey) {
        setRecording(null);
        setNote(null);
        return;
      }
      const keys = canonical(recorded(event));
      const verdict = check(recording, keys);
      if ("ok" in verdict) {
        save({ [recording]: keys });
        setRecording(null);
        setNote(null);
        say("Saved");
      } else if ("refused" in verdict) {
        setNote({ id: recording, refused: verdict.refused });
        say(verdict.refused);
      } else {
        setRecording(null);
        setNote({ id: recording, clash: verdict.clash, keys });
        say(`${keyText(keys)} is ${SHORTCUTS[verdict.clash].label}`);
      }
    };
    window.addEventListener("keydown", take, true);
    return () => window.removeEventListener("keydown", take, true);
  }, [recording, say]);

  const focusKey = (id: ShortcutId) => document.querySelector<HTMLElement>(`[data-eid="shortcuts.key.${id}"]`)?.focus();
  const start = (id: ShortcutId) => {
    setRecording(id);
    setNote(null);
    say("Press keys…");
  };

  const chord = (label: string, id: ShortcutId, keys: string | null) => {
    const chips = keys === null ? <span className="kss-nokey">None</span> : keyChips(keys).map((chip) => <kbd key={chip}>{chip}</kbd>);
    const fixed = changeable(id);
    if (fixed !== true)
      return (
        <span className="kss-chord" data-eid={`shortcuts.key.${id}`} data-tip={fixed} data-tip-side="top">
          {chips}
        </span>
      );
    const home = keyText(defaultKeys(id));
    return (
      <>
        <button
          type="button"
          className="kss-chord kss-set"
          data-eid={`shortcuts.key.${id}`}
          data-recording={recording === id || undefined}
          aria-label={recording === id ? `${label}: Press keys…` : `${label}: ${keys === null ? "None" : keyText(keys)}, change`}
          onClick={() => start(id)}
          onBlur={() => setRecording((now) => (now === id ? null : now))}
        >
          {recording === id ? "Press keys…" : chips}
        </button>
        {Object.hasOwn(entries, id) && (
          <IconAct
            icon={RotateCcw}
            eid={`shortcuts.key.${id}.reset`}
            label={`Reset ${label} to ${home}`}
            tip={`Reset to ${home}`}
            onClick={() => {
              save({ [id]: undefined });
              focusKey(id);
            }}
          />
        )}
      </>
    );
  };

  const notes = (ids: ShortcutId[]) =>
    ids.map((id) => {
      if (note?.id === id && "clash" in note)
        return (
          <div key={id} className="kss-note kss-clash" data-eid={`shortcuts.key.${id}.clash`}>
            <span>{`${keyText(note.keys)} is ${SHORTCUTS[note.clash].label}`}</span>
            <Act
              eid="shortcuts.reassign"
              autoFocus
              onClick={() => {
                save({ [id]: note.keys, [note.clash]: null });
                setNote(null);
                say("Saved");
                focusKey(id);
              }}
            >
              Reassign
            </Act>
            <Act
              eid="shortcuts.cancel"
              onClick={() => {
                setNote(null);
                focusKey(id);
              }}
            >
              Cancel
            </Act>
          </div>
        );
      const reason = note?.id === id && "refused" in note ? note.refused : errors[id];
      return (
        reason && (
          <p key={id} className="kss-note kss-bad" data-eid={`shortcuts.key.${id}.note`}>
            {reason}
          </p>
        )
      );
    });

  return (
    <>
      <div className="kss-head">
        <Dialog.Title className="t-title">Keyboard shortcuts</Dialog.Title>
        <Button
          size="small"
          className="filter-chip"
          data-eid="shortcuts.changed"
          aria-pressed={filtered}
          disabled={ids.length === 0}
          focusableWhenDisabled
          data-tip={ids.length === 0 ? "No key is changed" : undefined}
          onClick={() => setOnlyChanged(!filtered)}
        >
          Changed
        </Button>
        {ids.length > 0 && (
          <Act
            eid="shortcuts.reset"
            onClick={() => {
              keep(KEYS, null);
              setOnlyChanged(false);
              find.current?.focus();
            }}
          >
            Reset all
          </Act>
        )}
        <Close eid="shortcuts.close" />
      </div>
      <label className="kss-find">
        <Search size={16} strokeWidth={1.75} aria-hidden="true" />
        <input ref={find} data-eid="shortcuts.find" type="text" role="searchbox" aria-label="Search shortcuts" placeholder="Search shortcuts" autoFocus spellCheck={false} value={query} onChange={(event) => setQuery(event.target.value)} />
      </label>
      {/* A stop of its own, so the keyboard alone can scroll it where no row's key takes focus (all fixed, as Watchlist's). */}
      <div className="kss-list" role="region" aria-label="Shortcuts" tabIndex={0}>
        {found.map(({ group, rows }) => (
          <section key={group} className="kss-group" aria-label={group}>
            <h3 className="kss-label">{group}</h3>
            <ul>
              {rows.map(([label, keys]) => (
                <li key={label} className="kss-row">
                  <span className="kss-words">{label}</span>
                  <span className="kss-keys">
                    {keys.map(([id, chordKeys], at) => (
                      <Fragment key={id}>
                        {at > 0 && <span className="kss-or">or</span>}
                        {chord(label, id, chordKeys)}
                      </Fragment>
                    ))}
                  </span>
                  {notes(keys.map(([id]) => id))}
                </li>
              ))}
            </ul>
          </section>
        ))}
        {brief && (
          <Act eid="shortcuts.all" onClick={() => setAll(true)}>
            Show all
          </Act>
        )}
        {found.length === 0 && query.trim() && <p className="kss-none">No shortcut matches “{query.trim()}”</p>}
        {stray.length > 0 && (
          <ul className="kss-stray">
            {stray.map((name) => (
              <li key={name} className="kss-row" data-eid={`shortcuts.stray.${name}`}>
                <code className="kss-words code">{name}</code>
                <IconAct icon={RotateCcw} eid={`shortcuts.stray.${name}.reset`} label={`Remove ${name}`} onClick={() => save({ [name]: undefined })} />
                <p className="kss-note kss-bad">{errors[name]}</p>
              </li>
            ))}
          </ul>
        )}
      </div>
      <Said said={said} className="said-unseen" aria-live="polite" />
    </>
  );
}
