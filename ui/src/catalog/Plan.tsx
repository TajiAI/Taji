// The requirements sheet: what a playbook's `## Desk` would build, or what a live desk reads (its recipe read back), as
// `desks/new`'s `dry` plans it, item by item in the order served. A playbook's has one act, Build desk, posting the same ask
// without `dry`; a desk's adds each item's provider and the desk's accounts, and replans as the `link` node moves. A gap
// never holds the build back: it is a next step, so no state wears --up or --down. A playbook's params take their defaults.
import { Dialog } from "@base-ui/react/dialog";
import { createColumnHelper } from "@tanstack/react-table";
import { Ban, CircleCheck, CircleDashed, type LucideIcon } from "lucide-react";
import { useEffect, useRef, useState, type FormEvent } from "react";
import { AccountMark, nameParts, stateWords, useMarks } from "@taji/kit/book/AccountFace";
import { named } from "@taji/kit/link/forms";
import { type AccountRow, type LinkNode, read, Refused, useNode, verb } from "@taji/plugin";
import type { components } from "@taji/wire";
import { Field, Input } from "@taji/kit/liquikit/field";
import { useCompact } from "@taji/kit/shell/compact";
import Table, { features } from "@taji/kit/table/Table";
import { said as sentence } from "@taji/kit/trade/refusal";
import Act from "@taji/kit/ui/Act";
import Float from "@taji/kit/ui/Float";
import { Close } from "@taji/kit/ui/IconAct";
import Said, { useSaid } from "@taji/kit/ui/Said";
import PhoneSheet from "@taji/kit/ui/Sheet";
import type { FormsNode, LinkForm } from "../link/forms";
import Needs from "../link/Needs";
import { openLink } from "../link/Sheet";
import "./plan.css";

type Founded = components["schemas"]["DeskFounded"];
type Item = components["schemas"]["RecipeItem"];
type State = components["schemas"]["State"];
type Need = components["schemas"]["NeedPlan"];
type Recipe = components["schemas"]["DeskRecipe"];
/** The playbook built: `desk` the Desk whose saved playbook it is. */
export type Playbook = { id: string; desk?: string };
/** What the sheet plans: a playbook's desk to build, or a live desk by id. */
export type Of = { playbook: Playbook } | { desk: string };

const STATES: Record<State, { word: string; icon: LucideIcon; count: (n: number) => string }> = {
  ready: { word: "Ready", icon: CircleCheck, count: (n) => `${n} ready` },
  no_data: { word: "Needs data", icon: CircleDashed, count: (n) => `${n} ${n === 1 ? "needs" : "need"} data` },
  not_built: { word: "Not built", icon: Ban, count: (n) => `${n} not built` },
  // A pane's states on the layout, which a playbook's plan never serves: the type shares the layout's.
  checking: { word: "Checking", icon: CircleDashed, count: (n) => `${n} checking` },
  waiting: { word: "Waiting for you", icon: CircleDashed, count: (n) => `${n} waiting for you` },
  live: { word: "Live", icon: CircleCheck, count: (n) => `${n} live` },
  fault: { word: "Fault", icon: Ban, count: (n) => `${n} ${n === 1 ? "fault" : "faults"}` },
  stale: { word: "Stale", icon: Ban, count: (n) => `${n} stale` },
  unread: { word: "Not read", icon: Ban, count: (n) => `${n} not read` },
};

/** `9 ready · 2 need data · 1 not built`, a state none is in left out. */
export const countLine = (items: Item[]) =>
  (Object.keys(STATES) as State[])
    .flatMap((state) => {
      const n = items.filter((item) => item.state === state).length;
      return n > 0 ? [STATES[state].count(n)] : [];
    })
    .join(" · ");

const col = createColumnHelper<typeof features, Item>();
const ITEM = col.display({ id: "item", header: "Item", meta: { width: "24%", td: "plan-item" }, cell: (c) => c.row.original.title });
const STATE = col.display({
  id: "state",
  header: "State",
  meta: { width: "18%", td: "plan-state" },
  cell: (c) => {
    const { word, icon: Icon } = STATES[c.row.original.state];
    return (
      <>
        <Icon size={16} strokeWidth={1.75} aria-hidden="true" />
        {word}
      </>
    );
  },
});
const SENTENCE = col.display({ id: "sentence", header: "Details", meta: { td: "plan-sentence" }, cell: (c) => c.row.original.sentence });
const COLUMNS = col.columns([ITEM, STATE, SENTENCE]);

const FRESH: Record<NonNullable<Need["need"]["fresh"]>, string> = { realtime: "as it happens", delayed: "delayed", close: "as of the close" };
/** How a need is kept, in its own words: `as of the close, 10y back`; empty where it says neither. */
const kept = ({ need }: Need) =>
  [need.fresh && FRESH[need.fresh], need.back && (/^\d{4}-/.test(need.back) ? `from ${need.back}` : `${need.back} back`)].filter(Boolean).join(", ");
const distinct = (words: string[]) => [...new Set(words)];

/** A desk's item's providers: those its reads ask, else, for a gap some would fill, the Link provider picker. */
function From({ item, forms }: { item: Item; forms: LinkForm[] }) {
  const markOf = useMarks();
  const would = distinct(item.needs.flatMap((one) => one.would));
  if (item.state === "no_data" && would.length > 0) return <Needs would={would} sentence={item.sentence} />;
  return distinct(item.needs.flatMap((one) => one.asks)).map((id) => {
    const mark = markOf(id);
    return (
      <span key={id} className="plan-from" data-provider={id}>
        {mark ? <img className="plan-mark" src={mark.src} alt="" /> : <i className="plan-mark" />}
        {forms.find((one) => one.plugin === id)?.title ?? named(id)}
      </span>
    );
  });
}

const deskColumns = (forms: LinkForm[]) =>
  col.columns([
    ITEM,
    STATE,
    col.display({ id: "from", header: "From", meta: { width: "22%", td: "plan-from-cell" }, cell: (c) => <From item={c.row.original} forms={forms} /> }),
    col.display({
      id: "sentence",
      header: "Details",
      meta: { td: "plan-sentence" },
      cell: (c) => {
        const how = distinct(c.row.original.needs.map(kept).filter(Boolean)).join("; ");
        // A ready row's State says Ready and its From names the provider: only how it is kept is left to say.
        if (c.row.original.state === "ready") return <span className="plan-kept">{how}</span>;
        return (
          <>
            {c.row.original.sentence}
            {how && <span className="plan-kept"> · {how}</span>}
          </>
        );
      },
    }),
  ]);

/** The form that links `row`'s brokerage on its stage, else the brokerage's one form; none where it has no form. */
const formOf = (row: AccountRow, forms: LinkForm[]) =>
  (forms.find((one) => one.plugin === row.brokerage && one.env === (row.live ? "live" : "paper")) ?? forms.find((one) => one.plugin === row.brokerage))?.form;

/** The desk's brokerage accounts, each its mark, name and state; an unbound one's Connect opens its link sheet. */
function Accounts({ rows, forms }: { rows: AccountRow[]; forms: LinkForm[] }) {
  if (rows.length === 0) return null;
  return (
    <section className="plan-accounts" data-eid="plan.accounts" aria-label="Accounts">
      <h3 className="plan-sub">Accounts</h3>
      <ul>
        {rows.map((row) => {
          const { name, tail } = nameParts(row);
          const form = row.state === "unbound" ? formOf(row, forms) : undefined;
          return (
            <li key={row.id} className="plan-account" data-eid={`plan.account.${row.id}`} data-state={row.state}>
              <AccountMark brokerage={row.brokerage} />
              <span className="plan-account-nm">
                {name}
                {tail && <span className="num"> {tail}</span>}
              </span>
              <span className="plan-account-state">{stateWords({ state: row.state, liveness: null }).word}</span>
              {form && (
                <Act eid={`plan.account.${row.id}.connect`} onClick={() => openLink(form)}>
                  Connect
                </Act>
              )}
            </li>
          );
        })}
      </ul>
    </section>
  );
}

export default function Plan({ of, title, onClose, onBuilt }: { of: Of; title: string; onClose: () => void; onBuilt?: () => void }) {
  const phone = useCompact() !== null;
  const playbook = "playbook" in of ? of.playbook : null;
  const [id, from] = [playbook?.id, playbook?.desk];
  const desk = "desk" in of ? of.desk : null;
  const [name, setName] = useState(title);
  const [plan, setPlan] = useState<Founded | null>(null);
  const [unplanned, setUnplanned] = useState<string | null>(null);
  const [said, say] = useSaid();
  const [building, setBuilding] = useState(false);
  const field = useRef<HTMLInputElement>(null);
  const link = useNode<LinkNode>("link").data;
  const forms = useNode<FormsNode>("link/forms").data?.forms ?? [];
  const linked = desk === null ? null : link;

  // biome-ignore lint/correctness/useExhaustiveDependencies: a desk's plan is the link's, asked again whenever the node moves
  useEffect(() => {
    let live = true;
    const ask = async () => {
      if (id !== undefined) return verb("desks/new", { name: title, playbook: { id, desk: from }, dry: true });
      const recipe = await read(`desk/${desk}/recipe`).then(
        (answer) => (answer as Recipe).recipe,
        (error: unknown) => {
          if (error instanceof Refused) return { status: error.status, body: error.body };
          throw error;
        },
      );
      return "status" in recipe ? recipe : verb("desks/new", { name: title, recipe, dry: true });
    };
    void ask().then((answer) => {
      if (!live) return;
      if (answer.status === 200) setPlan(answer.body as Founded);
      else setUnplanned(sentence(answer.body));
    });
    return () => {
      live = false;
    };
  }, [id, from, desk, title, linked]);

  const build = async (event: FormEvent) => {
    event.preventDefault();
    if (!playbook) return;
    say(null);
    setBuilding(true);
    const answer = await verb("desks/new", { name, playbook: { id: playbook.id, desk: playbook.desk } });
    setBuilding(false);
    if (answer.status === 200) onBuilt?.();
    else say(sentence(answer.body));
  };

  const heading = desk === null ? `New desk from ${title}` : `What ${title} reads`;
  const body = (
    <form className="plan" data-eid="plan" onSubmit={(event) => void build(event)}>
      {playbook && (
        <Field.Root className="plan-name">
          <Field.Label>Name</Field.Label>
          <Input ref={field} name="name" autoComplete="off" value={name} onChange={(event) => setName(event.target.value)} data-eid="plan.name" />
        </Field.Root>
      )}
      <p className="plan-count" data-eid="plan.count">
        {plan && countLine(plan.items)}
      </p>
      <Table
        columns={desk === null ? COLUMNS : deskColumns(forms)}
        rows={plan?.items ?? []}
        rowKey={(item) => item.path}
        label="What the desk needs"
        empty={
          unplanned ?? (
            <p className="pending-line" role="status">
              Reading what it needs…
            </p>
          )
        }
        rowProps={(item) => ({ "data-eid": `plan.row.${item.path}`, "data-state": item.state })}
      />
      {desk !== null && <Accounts rows={link?.accounts ?? []} forms={forms} />}
      {playbook && (
        <>
          <Said as="p" role="alert" className="plan-said" data-eid="plan.said" said={said} />
          <div className="plan-acts">
            <Act type="submit" variant="prominent" eid="plan.build" disabled={building}>
              Build desk
            </Act>
          </div>
        </>
      )}
    </form>
  );

  if (phone)
    return (
      <PhoneSheet open height="hug" onHeight={() => {}} onClose={onClose} title={heading}>
        {body}
      </PhoneSheet>
    );
  return (
    <Dialog.Root open onOpenChange={(open) => !open && onClose()}>
      <Dialog.Portal>
        <Dialog.Backdrop className="scrim" />
        <Dialog.Popup className="plan-float" data-eid="plan.dialog" initialFocus={playbook ? field : undefined} render={(props) => <Float {...props} corner="--r-glass-dialog" />}>
          <div className="plan-top">
            <Dialog.Title className="plan-title">{heading}</Dialog.Title>
            <Close eid="plan.close" />
          </div>
          {body}
        </Dialog.Popup>
      </Dialog.Portal>
    </Dialog.Root>
  );
}
