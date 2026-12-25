// The one caret right of Indicators: a popover of two tabs, Indicators (the starred scripts A–Z, a click adding
// one to the head's chart) and Templates (Save indicator template…, the recently used, and Open template…'s dialog of
// My templates and the built-ins). Templates are the kernel's settings (`templates.ts`); a template applies all or nothing.
import { Dialog } from "@base-ui/react/dialog";
import { Popover } from "@base-ui/react/popover";
import { Tabs } from "@base-ui/react/tabs";
import { ChartColumn, ChartLine, CloudUpload, Folder, Search, Smile, Trash2, User } from "lucide-react";
import { useState, type ReactElement } from "react";
import { read, Refused, useNode, verb } from "@taji/plugin";
import { said } from "@taji/kit/trade/refusal";
import { Caret } from "@taji/kit/shell/tbglyphs";
import { Item } from "@taji/kit/ui/bar";
import { Updown } from "@taji/kit/ui/Select";
import { useScrollRegion } from "@taji/kit/ui/scrollRegion";
import { addRow, favourites, useCatalog, useStars, type CatalogRow } from "./Catalog";
import { Check, Head } from "@taji/kit/chart/Sheet";
import { shortOf } from "./looks";
import {
  applyTemplate,
  availability,
  BUILT_INS,
  dropRecent,
  kept,
  markRecent,
  rawInterval,
  readRecent,
  readTemplates,
  templateOf,
  wordsOf,
  writeTemplates,
  type Bound,
  type Template,
} from "./templates";
import "@taji/kit/trade/confirm.css";
import "./templates.css";
import { Alert } from "@taji/kit/ui/Alert";
import { useDrag } from "@taji/kit/ui/drag";
import Float from "@taji/kit/ui/Float";
import { PopoverPop, PopoverTrigger } from "@taji/kit/ui/Pop";
import { enter } from "@taji/kit/shell/keys";
import Act from "@taji/kit/ui/Act";

type Pop = "indicators" | "templates";
type Tab = "mine" | "technicals" | "financials";
/** The dialog reopens on the tab it was closed on, as it does. */
let lastTab: Tab = "mine";

const NO_STARS = "Star an indicator in Indicators to list it here";

export default function IndicatorMenus({
  eid,
  chart,
  symbol,
  timeframe,
  onRefusal,
}: {
  /** The caret's own, `w.<pane>.favorites`. */
  eid: string;
  /** The head's chart node; null disables both. */
  chart: string | null;
  symbol: string | null;
  timeframe: string | null;
  onRefusal: (line: string | null) => void;
}) {
  const stars = useStars();
  const catalog = useCatalog(chart) ?? [];
  /** Undefined until the read answers: no apply or save before it. */
  const bound = useNode<Bound[]>(chart ? `${chart}/indicators` : null).data;
  const [popped, setPopped] = useState(false);
  const [pop, setPop] = useState<Pop>("indicators");
  const [saving, setSaving] = useState(false);
  const [opening, setOpening] = useState(false);
  const [mine, setMine] = useState(readTemplates);
  const starredRows = favourites(catalog, stars);
  const recent = readRecent()
    .map((name) => mine.find((one) => one.name === name) ?? builtIn(name, catalog))
    .filter((one): one is Template => one !== undefined);

  const apply = async (template: Template) => {
    if (!chart || !bound) return;
    onRefusal(null);
    try {
      const refused = await applyTemplate(chart, bound, template, { symbol, timeframe }, {
        post: (post) => verb(post.path, post.body),
        ids: async () => ((await read(`${chart}/indicators`)) as Bound[]).map(({ id }) => id),
      });
      if (refused) return onRefusal(said(refused.body));
    } catch (error) {
      return onRefusal(error instanceof Refused ? said(error.body) : String(error));
    }
    markRecent(template.name);
    setMine(readTemplates());
  };
  const save = (template: Template) => {
    writeTemplates(kept(readTemplates(), template));
    markRecent(template.name);
    setMine(readTemplates());
  };
  const remove = (name: string) => {
    writeTemplates(readTemplates().filter((one) => one.name !== name));
    dropRecent(name);
    setMine(readTemplates());
  };
  const then = (act: () => void) => () => (setPopped(false), act());

  return (
    <>
      <Popover.Root open={popped} onOpenChange={setPopped}>
        <Item
          render={<PopoverTrigger />}
          className="tb-btn tb-fav"
          data-eid={eid}
          aria-label="Favorite indicators and indicators templates"
          data-tip="Favorite indicators and indicators templates"
          data-tip-side="bottom"
          disabled={!chart}
        >
          <Caret />
        </Item>
        <PopoverPop className="fi-pop" data-eid={`${eid}.menu`} data-tab={pop}>
          <Tabs.Root value={pop} onValueChange={(next: Pop) => setPop(next)}>
            <Tabs.List className="fi-tabs" aria-label="Favorites" activateOnFocus>
              {(["indicators", "templates"] as const).map((one) => (
                <Tabs.Tab key={one} value={one} className="fi-tab" data-eid={`${eid}.${one}`}>
                  {one === "indicators" ? "Indicators" : "Templates"}
                </Tabs.Tab>
              ))}
            </Tabs.List>
          </Tabs.Root>
          {pop === "indicators" ? (
            <>
              <div className="fi-head">Favorite indicators</div>
              {starredRows.map((row) => (
                <button key={row.indicator.name} type="button" className="fi-item" data-name={row.indicator.name} onClick={then(() => chart && void addRow(chart, row))}>
                  {row.title}
                </button>
              ))}
              {starredRows.length === 0 && <div className="fi-none">{NO_STARS}</div>}
            </>
          ) : (
            <>
              <Row eid="templates.save" icon={<CloudUpload size={20} strokeWidth={1.5} />} label="Save indicator template…" disabled={!bound} onClick={then(() => setSaving(true))} />
              {recent.length > 0 && (
                <>
                  <div className="fi-head tm-head">Recently used</div>
                  {recent.map((one) => (
                    <button key={one.name} type="button" className="fi-item tm-recent" disabled={!bound} onClick={then(() => void apply(one))}>
                      <span className="tm-name">{one.name}</span>
                      <span className="tm-words">{wordsOf(one, catalog)}</span>
                    </button>
                  ))}
                </>
              )}
              <Row eid="templates.open" icon={<Folder size={20} strokeWidth={1.5} />} label="Open template…" onClick={then(() => setOpening(true))} />
            </>
          )}
        </PopoverPop>
      </Popover.Root>
      {chart && bound && saving && (
        <SaveDialog
          symbol={symbol}
          timeframe={timeframe}
          words={bound.map(({ definition }) => shortOf(catalog, definition.id, definition.source)).join(", ")}
          onSave={(name, remember) => save(templateOf(name, bound, { symbol, timeframe }, remember))}
          onClose={() => setSaving(false)}
        />
      )}
      {chart && opening && (
        <TemplatesDialog
          mine={mine}
          catalog={catalog}
          ready={bound !== undefined}
          onApply={(one) => (setOpening(false), void apply(one))}
          onRemove={remove}
          onSave={() => (setOpening(false), setSaving(true))}
          onClose={() => setOpening(false)}
        />
      )}
    </>
  );
}

/** A built-in by name, as Taji can apply it; undefined when it cannot. */
function builtIn(name: string, catalog: CatalogRow[]): Template | undefined {
  const built = BUILT_INS.find((one) => one.name === name);
  const can = built && availability(built, catalog);
  return can && "template" in can ? can.template : undefined;
}

function Row({ eid, icon, label, disabled, onClick }: { eid: string; icon: ReactElement; label: string; disabled?: boolean; onClick: () => void }) {
  return (
    <button type="button" className="fi-item tm-row" data-eid={eid} disabled={disabled} onClick={onClick}>
      <span className="tm-ico">{icon}</span>
      {label}
    </button>
  );
}

/** The Save indicator template: a name of at most 64, Remember Symbol and Interval, the chart's indicators. */
function SaveDialog({
  symbol,
  timeframe,
  words,
  onSave,
  onClose,
}: {
  symbol: string | null;
  timeframe: string | null;
  words: string;
  onSave: (name: string, remember: { symbol: boolean; interval: boolean }) => void;
  onClose: () => void;
}) {
  const [name, setName] = useState("");
  const [remember, setRemember] = useState({ symbol: false, interval: false });
  const trimmed = name.trim();
  const save = () => {
    if (!trimmed) return;
    onSave(trimmed, remember);
    onClose();
  };
  return (
    <Dialog.Root open onOpenChange={(open) => !open && onClose()}>
      <Dialog.Portal>
        <Dialog.Popup className="sheet ts-dialog" render={(props) => <Float {...props} corner="--r-glass-dialog" drag />} data-eid="templates.save.dialog">
          <Head title="Save indicator template" />
          <div className="ts-body">
            <label className="ts-label" htmlFor="ts-name">
              Template name
            </label>
            <span className="ts-field">
              <button type="button" className="ts-emoji" aria-label="Emoji" data-tip="Emoji in a name are not in Taji yet" disabled>
                <Smile size={18} strokeWidth={1.5} />
              </button>
              <input
                id="ts-name"
                data-eid="templates.save.name"
                autoFocus
                maxLength={64}
                spellCheck={false}
                value={name}
                onChange={(event) => setName(event.target.value)}
                onKeyDown={(event) => enter(event) && save()}
              />
              <button type="button" className="ts-names" aria-label="Saved templates" data-tip="Open template… lists your saved templates" disabled>
                <Updown />
              </button>
            </span>
            <Check
              label="Remember Symbol"
              on={remember.symbol}
              onChange={(on) => setRemember({ ...remember, symbol: on })}
              tip={`Selecting this option will set the ${symbol ?? "chart's"} symbol on the chart when this template is applied`}
            />
            <Check
              label="Remember Interval"
              on={remember.interval}
              onChange={(on) => setRemember({ ...remember, interval: on })}
              tip={`Selecting this option will set the ${timeframe ? rawInterval(timeframe) : "chart's"} interval on the chart when this template is applied`}
            />
            <div className="ts-label ts-saved">Saved indicators</div>
            <div className="ts-words" data-eid="templates.save.indicators">
              {words}
            </div>
          </div>
          <div className="sh-foot">
            <Dialog.Close className="sh-btn">Cancel</Dialog.Close>
            <button type="button" className="sh-btn sh-ok" data-eid="templates.save.go" disabled={!trimmed} onClick={save}>
              Save
            </button>
          </div>
        </Dialog.Popup>
      </Dialog.Portal>
    </Dialog.Root>
  );
}

type Shown = { template?: Template; name: string; words: string; why?: string };

/** The Indicator templates dialog: search, My templates, Technicals and Financials; a row applies its template. */
function TemplatesDialog({
  mine,
  catalog,
  ready,
  onApply,
  onRemove,
  onSave,
  onClose,
}: {
  mine: Template[];
  catalog: CatalogRow[];
  /** The chart's indicators are read: a row may apply. */
  ready: boolean;
  onApply: (template: Template) => void;
  onRemove: (name: string) => void;
  onSave: () => void;
  onClose: () => void;
}) {
  const [tab, setTab] = useState(lastTab);
  const [query, setQuery] = useState("");
  const [deleting, setDeleting] = useState<string | null>(null);
  const drag = useDrag();
  const scroll = useScrollRegion<HTMLUListElement>();
  const pick = (to: Tab) => setTab((lastTab = to));
  const rows: Shown[] =
    tab === "mine"
      ? mine.map((one) => ({ template: one, name: one.name, words: wordsOf(one, catalog) }))
      : BUILT_INS.filter((one) => one.tab === tab).map((one) => {
          const can = availability(one, catalog);
          return "template" in can ? { template: can.template, name: one.name, words: one.words } : { name: one.name, words: one.words, why: can.why };
        });
  const words = query.trim().toLowerCase();
  const shown = rows
    .filter((row) => row.name.toLowerCase().includes(words))
    .map((row) => (ready || !row.template ? row : { ...row, template: undefined, why: "Reading the chart's indicators" }));
  const nav = (id: Tab, name: string, icon: ReactElement) => (
    <Tabs.Tab value={id} className="ix-item">
      <span className="ix-ic">{icon}</span>
      <span className="ix-lb">{name}</span>
    </Tabs.Tab>
  );
  return (
    <Dialog.Root open onOpenChange={(open) => !open && onClose()}>
      <Dialog.Portal>
        <Dialog.Popup className="sheet ix it-dialog" render={(props) => <Float {...props} corner="--r-glass-dialog" drag />} data-eid="templates.dialog" data-tab={tab}>
          <Head title="Indicator templates" />
          <label className="ix-well">
            <Search size={28} strokeWidth={1.5} absoluteStrokeWidth />
            <input data-eid="templates.search" aria-label="Search" placeholder="Search" autoFocus spellCheck={false} value={query} onChange={(event) => setQuery(event.target.value)} />
          </label>
          <Tabs.Root className="ix-main" orientation="vertical" value={tab} onValueChange={(next: Tab) => pick(next)}>
            <Tabs.List className="ix-nav" aria-label="Sections" activateOnFocus>
              {nav("mine", "My templates", <User size={18} strokeWidth={1.5} />)}
              {nav("technicals", "Technicals", <ChartLine size={18} strokeWidth={1.5} />)}
              {nav("financials", "Financials", <ChartColumn size={18} strokeWidth={1.5} />)}
            </Tabs.List>
            {tab === "mine" && mine.length === 0 ? (
              <div className="it-empty" data-eid="templates.empty">
                <b>Seems that you don't have any templates now</b>
                <span>You can save current chart view as a template.</span>
                <button type="button" className="sh-btn sh-ok" onClick={onSave}>
                  Save indicator template
                </button>
              </div>
            ) : (
              <div className="ix-pane">
                <div className="ix-head it-head">Template name</div>
                <ul className="ix-list it-list rows" aria-label="Templates" {...scroll}>
                  {shown.map((row) => (
                    <li key={row.name} className="it-row" data-name={row.name} data-tip={row.why} onClick={() => row.template && onApply(row.template)}>
                      <button type="button" className="row-go" disabled={!row.template}>
                        <span className="it-name">{row.name}</span>
                        {row.words && <span className="it-words">{row.words}</span>}
                      </button>
                      {tab === "mine" && (
                        <button
                          type="button"
                          className="it-trash"
                          aria-label={`Remove ${row.name}`}
                          data-tip="Remove"
                          onClick={(event) => (event.stopPropagation(), setDeleting(row.name))}
                        >
                          <Trash2 size={16} strokeWidth={1.5} />
                        </button>
                      )}
                    </li>
                  ))}
                </ul>
              </div>
            )}
          </Tabs.Root>
          <Alert.Root open={deleting !== null} onOpenChange={(open) => !open && setDeleting(null)}>
            <Alert.Popup className="confirm" data-eid="templates.delete" ref={drag.ref}>
              <Alert.Title data-drag>Remove this template?</Alert.Title>
              <Alert.Description className="cf-said">{`Doing this will permanently remove your "${deleting}" indicator template.`}</Alert.Description>
              <Alert.Actions>
                <Alert.Close>
                  Cancel
                </Alert.Close>
                <Act variant="danger" eid="templates.delete.go" onClick={() => (deleting && onRemove(deleting), setDeleting(null))}>
                  Remove
                </Act>
              </Alert.Actions>
            </Alert.Popup>
          </Alert.Root>
        </Dialog.Popup>
      </Dialog.Portal>
    </Dialog.Root>
  );
}
