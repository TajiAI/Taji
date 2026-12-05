// The Watchlists dialog (⇧W, Open list…) on the Layouts dialog's shell: the lists searched by name, the
// flagged lists read off the Desk's flags, the created lists by name with the current one lit; a row picks its list,
// its hover acts star (Add to favorites: the list joins the widget's favourites strip), rename, copy or remove it. Hotlists: a country's market pills, its picker (the Sources view) and the
// nine lists (`hotlists.ts`); a list opens read-only in the widget, empty where no linked provider ranks it.
import { Dialog } from "@base-ui/react/dialog";
import { ChevronLeft, Copy, Flame, Pencil, ScrollText, Search, Share2, Star, Trash2, X } from "lucide-react";
import { useRef, useState } from "react";
import { keep, setting } from "@taji/plugin";
import CountryFlag from "@taji/kit/ui/CountryFlag";
import { FlagChip, flaggedLists } from "@taji/kit/desk/flags";
import { LISTS, REGIONS, countryOf, isPill, type Hotlist, type Pill } from "./hotlists";
import type { WatchNode } from "./Watchlist";
import Float from "@taji/kit/ui/Float";
import Said, { useSaid } from "@taji/kit/ui/Said";
import { Updown } from "@taji/kit/ui/Select";

export type Hot = { list: Hotlist; pill: Pill };

const SHARED = "Sharing needs a hosted list, which Taji doesn't have";
const SHOWN = "The list shown can't be removed: open another list first";

const PILL_KEY = "taji.hotlists.pill";

function pillAtStart(): Pill {
  const held = setting<unknown>(PILL_KEY, null);
  return isPill(held) ? held : REGIONS[0]![1][0]![1][0]!;
}


export default function Watchlists({
  list,
  hot,
  favorites,
  onPick,
  onHot,
  onFavorite,
  onRename,
  onCopy,
  onRemove,
  onClose,
}: {
  list: WatchNode;
  hot: Hot | null;
  /** The lists starred, each in the widget's favourites strip. */
  favorites: string[];
  onPick: (name: string) => Promise<string | null>;
  onHot: (hot: Hot) => void;
  onFavorite: (name: string) => void;
  onRename: (name: string) => void;
  onCopy: (name: string) => void;
  onRemove: (name: string) => Promise<string | null>;
  onClose: () => void;
}) {
  const [query, setQuery] = useState("");
  const [said, setSaid] = useSaid();
  const [section, setSection] = useState<"mine" | "hot">(hot ? "hot" : "mine");
  const [pill, setPill] = useState<Pill>(hot?.pill ?? pillAtStart);
  const [sources, setSources] = useState(false);
  const search = useRef<HTMLInputElement>(null);
  const choose = (next: Pill) => {
    setPill(next);
    keep(PILL_KEY, next);
  };
  const [country, pills] = countryOf(pill);
  const hit = (name: string) =>
    name.toLowerCase().includes(query.trim().toLowerCase());
  const flags = flaggedLists(list.flags).filter((flag) => hit(flag.list));
  const created = list.lists
    .filter((one) => hit(one.name))
    .sort((a, b) =>
      a.name.localeCompare(b.name, undefined, { sensitivity: "base" }),
    );
  const pick = async (name: string) => {
    const refused = name === list.name && !hot ? null : await onPick(name);
    if (refused) setSaid(refused);
    else onClose();
  };
  const stop = (act: () => void) => (event: React.MouseEvent) => {
    event.stopPropagation();
    act();
  };
  return (
    <Dialog.Root open onOpenChange={(open) => !open && onClose()}>
      <Dialog.Portal>
        <Dialog.Popup
          className="sheet lm-dialog wls" render={(props) => <Float {...props} corner="--r-glass-dialog" drag />}
          data-eid="watchlists.dialog"
          initialFocus={search}
        >
          {sources ? (
            <Sources
              country={country}
              onPick={(next) => {
                choose(next);
                setSources(false);
              }}
              onBack={() => setSources(false)}
            />
          ) : (
            <>
              <div className="lm-open-head" data-drag>
                <Dialog.Title className="dlg-t">Watchlists</Dialog.Title>
                <Dialog.Close className="dlg-x" aria-label="Close" data-tip="Close">
                  <X size={16} strokeWidth={1.75} />
                </Dialog.Close>
              </div>
              <label className="lm-search wls-search">
                <Search size={20} strokeWidth={1.5} />
                <input
                  ref={search}
                  placeholder="Search lists"
                  aria-label="Search lists"
                  data-eid="watchlists.search"
                  value={query}
                  onChange={(event) => setQuery(event.target.value)}
                />
              </label>
              <div className="wls-body">
                <nav className="wls-nav">
                  <button
                    type="button"
                    className="wls-tab"
                    aria-current={section === "mine" ? "page" : undefined}
                    onClick={() => setSection("mine")}
                  >
                    <ScrollText size={20} strokeWidth={1.5} />
                    My watchlists
                  </button>
                  <button
                    type="button"
                    className="wls-tab"
                    data-eid="watchlists.hotlists"
                    aria-current={section === "hot" ? "page" : undefined}
                    onClick={() => setSection("hot")}
                  >
                    <Flame size={20} strokeWidth={1.5} />
                    Hotlists
                  </button>
                </nav>
                {section === "hot" ? (
                  <div className="wls-lists wls-hotlists" data-eid="watchlists.hot">
                    <div className="wls-pills">
                      <div role="radiogroup" aria-label="Market" className="wls-pillset">
                        {pills.map((one) => (
                          <button
                            key={one}
                            type="button"
                            role="radio"
                            className="wls-pill"
                            aria-checked={one === pill}
                            onClick={() => choose(one)}
                          >
                            {one}
                          </button>
                        ))}
                      </div>
                      <button
                        type="button"
                        className="select"
                        data-eid="watchlists.country"
                        onClick={() => setSources(true)}
                      >
                        <CountryFlag country={country} size={18} />
                        <span className="select-v">{country}</span>
                        <Updown />
                      </button>
                    </div>
                    <div className="wls-head wls-hot-head">
                      <span>Hotlists</span>
                    </div>
                    <ul className="rows" aria-label="Hotlists">
                      {LISTS.filter(hit).map((one) => (
                        <li
                          key={one}
                          className="wls-row wls-hot"
                          data-eid="watchlists.hot.row"
                          data-name={one}
                          onClick={() => (onHot({ list: one, pill }), onClose())}
                        >
                          <button type="button" className="row-go" aria-current={(hot?.list === one && hot.pill === pill) || undefined}>
                            <span className="wls-name">{one}</span>
                          </button>
                        </li>
                      ))}
                    </ul>
                  </div>
                ) : (
                  <div className="wls-lists">
                    {flags.length > 0 && (
                      <>
                        <div className="wls-head">
                          <span>Flagged lists</span>
                          <span>Symbols</span>
                        </div>
                        <ul className="rows" aria-label="Flagged lists">
                          {flags.map((flag) => (
                            <li key={flag.id} className="wls-row" data-eid={`watchlists.flag.${flag.id}`}>
                              <FlagChip flag={flag.id} />
                              <span className="wls-name">{flag.list}</span>
                              <span className="wls-n">{flag.count}</span>
                            </li>
                          ))}
                        </ul>
                      </>
                    )}
                    <div className="wls-head">
                      <span>Created lists</span>
                      {flags.length === 0 && <span>Symbols</span>}
                    </div>
                    <ul className="rows" aria-label="Created lists">
                    {created.map((one) => {
                      const current = one.name === list.name;
                      const starred = favorites.includes(one.name);
                      return (
                        <li
                          key={one.name}
                          className="wls-row"
                          data-eid="watchlists.row"
                          data-name={one.name}
                          onClick={() => void pick(one.name)}
                        >
                          <button
                            type="button"
                            className="wls-act wls-star"
                            aria-label={`${starred ? "Remove" : "Add"} ${one.name} ${starred ? "from" : "to"} favorites`}
                            aria-pressed={starred}
                            data-tip={starred ? "Remove from favorites" : "Add to favorites"}
                            onClick={stop(() => onFavorite(one.name))}
                          >
                            <Star size={16} strokeWidth={1.75} fill={starred ? "currentColor" : "none"} />
                          </button>
                          <button type="button" className="row-go" aria-current={(current && !hot) || undefined}>
                            <span className="wls-name">{one.name}</span>
                          </button>
                          <button
                            type="button"
                            className="wls-act wls-rename"
                            aria-label={`Rename ${one.name}`}
                            data-tip="Rename"
                            onClick={stop(() => onRename(one.name))}
                          >
                            <Pencil size={14} strokeWidth={1.5} />
                          </button>
                          <span className="wls-n">{one.symbols}</span>
                          <span className="wls-acts">
                            <button
                              type="button"
                              className="wls-act"
                              aria-label={`Share ${one.name}`}
                              data-tip={SHARED}
                              disabled
                              onClick={(event) => event.stopPropagation()}
                            >
                              <Share2 size={16} strokeWidth={1.5} />
                            </button>
                            <button
                              type="button"
                              className="wls-act"
                              aria-label={`Make a copy of ${one.name}`}
                              data-tip="Make a copy"
                              onClick={stop(() => onCopy(one.name))}
                            >
                              <Copy size={16} strokeWidth={1.5} />
                            </button>
                            <button
                              type="button"
                              className="wls-act"
                              aria-label={`Remove ${one.name}`}
                              data-tip={current ? SHOWN : "Remove"}
                              disabled={current}
                              onClick={stop(() => void onRemove(one.name).then(setSaid))}
                            >
                              <Trash2 size={16} strokeWidth={1.5} />
                            </button>
                          </span>
                        </li>
                      );
                    })}
                    </ul>
                  </div>
                )}
              </div>
              <Said as="p" className="refusal lm-said" said={said} />
            </>
          )}
        </Dialog.Popup>
      </Dialog.Portal>
    </Dialog.Root>
  );
}

/** The Sources view in the dialog's place: each region's countries down two columns, a country over its
 *  exchanges; a pick returns with its first pill. */
function Sources({ country, onPick, onBack }: { country: string; onPick: (pill: Pill) => void; onBack: () => void }) {
  const [query, setQuery] = useState("");
  const q = query.trim().toLowerCase();
  const hit = ([name, pills]: [string, string[]]) => !q || name.toLowerCase().includes(q) || pills.some((one) => one.toLowerCase().includes(q));
  return (
    <>
      <div className="lm-open-head wls-src-head" data-drag>
        <button type="button" className="dlg-x wls-src-back" aria-label="Back" data-tip="Back" onClick={onBack}>
          <ChevronLeft size={16} strokeWidth={1.75} />
        </button>
        <Dialog.Title className="dlg-t">Sources</Dialog.Title>
        <Dialog.Close className="dlg-x" aria-label="Close" data-tip="Close">
          <X size={16} strokeWidth={1.75} />
        </Dialog.Close>
      </div>
      <label className="wls-src-search">
        <Search size={18} strokeWidth={1.5} />
        <input placeholder="Search" aria-label="Search sources" data-eid="watchlists.sources.search" value={query} autoFocus onChange={(event) => setQuery(event.target.value)} />
      </label>
      <div className="wls-src" data-eid="watchlists.sources">
        {REGIONS.map(([region, countries]) => {
          const shown = countries.filter(hit);
          return (
            shown.length > 0 && (
              <section key={region} aria-label={region}>
                <div className="wls-src-region">{region}</div>
                <div className="wls-src-grid" style={{ gridTemplateRows: `repeat(${Math.ceil(shown.length / 2)}, 46px)` }}>
                  {shown.map(([name, pills]) => (
                    <button key={name} type="button" className="wls-src-item" aria-current={name === country || undefined} onClick={() => onPick(pills[0]!)}>
                      <CountryFlag country={name} size={24} />
                      <span className="wls-src-name">{name}</span>
                      <span className="wls-src-codes">{pills.join(", ")}</span>
                    </button>
                  ))}
                </div>
              </section>
            )
          );
        })}
      </div>
    </>
  );
}
