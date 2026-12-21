// The builder's dialogs: `what-if-dialog` (Time shift days, IV shift %, Line style), held by the
// window; `edit-option-positions-dialog` (Add position: the expiry strip by month, a mini chain of Delta | Theo price |
// Size around Strike, Short / Long and a size per contract), Apply posting the whole leg set once; `adjust-dialog`
// (Set prices sets the draft's net, Scale its combos, Shift its strikes along the listed ones). Each closes on Cancel
// or ✕ unsent; nothing here posts but the Apply its parent hands it.
import { useMemo, useState, type ReactNode } from "react";
import { ChevronRight, Dialog, Dropdown, Float, spell, Table, Tabs, Trash2, X, type SpreadLeg } from "@taji/plugin/kit";
import { occOf, optionItem, optionOf, priceOf, shiftedLeg, sized, sizesOf, type Option, type PayoffAnswer, type WhatIf } from "./legs";
import { Refused, refusalLine, useChain, type ChainRow, type Expiry } from "@taji/plugin";
import { keyOf } from "./chain";
import { everyStrike, greek as greekText, MONTHS, price, shortDate, strikeText } from "./model";
import "./strategy.css";

function Shell({ eid, heading, className, onClose, children, foot }: { eid: string; heading: string; className: string; onClose: () => void; children: ReactNode; foot?: ReactNode }) {
  return (
    <Dialog.Root open onOpenChange={(open) => !open && onClose()}>
      <Dialog.Portal>
        <Dialog.Popup className={`sheet ob-dlg ${className}`} data-eid={eid} render={(props) => <Float {...props} corner="--r-glass-dialog" drag />}>
          <div className="dlg-head" data-drag>
            <Dialog.Title className="dlg-t">{heading}</Dialog.Title>
            <Dialog.Close className="dlg-x" data-eid={`${eid}.close`} aria-label="Close">
              <X size={16} strokeWidth={1.75} />
            </Dialog.Close>
          </div>
          {children}
          {foot && <div className="sh-foot">{foot}</div>}
        </Dialog.Popup>
      </Dialog.Portal>
    </Dialog.Root>
  );
}

const Cancel = ({ eid }: { eid: string }) => (
  <Dialog.Close className="sh-btn" data-eid={`${eid}.cancel`}>
    Cancel
  </Dialog.Close>
);

/** `Edit what-if` (or `Add what-if` for a new one): Cancel / Save, held by the window. */
export function WhatIfDialog({ was, onSave, onClose }: { was: WhatIf | null; onSave: (w: Pick<WhatIf, "days" | "iv" | "style">) => void; onClose: () => void }) {
  const [days, setDays] = useState(was?.days ? String(was.days) : "");
  const [iv, setIv] = useState(was?.iv ? String(was.iv) : "");
  const [style, setStyle] = useState<WhatIf["style"]>(was?.style ?? "dot");
  const [d, v] = [Number(days || 0), Number(iv || 0)];
  const ok = Number.isFinite(d) && d >= 0 && Number.isFinite(v) && (d > 0 || v !== 0);
  return (
    <Shell
      eid="what-if-dialog"
      heading={was ? "Edit what-if" : "Add what-if"}
      className="ob-dlg-whatif"
      onClose={onClose}
      foot={
        <>
          <Cancel eid="what-if-dialog" />
          <button type="button" className="sh-btn sh-ok" data-eid="what-if-dialog.save" disabled={!ok} onClick={() => onSave({ days: d, iv: v, style })}>
            Save
          </button>
        </>
      }
    >
      <div className="ob-form">
        <label htmlFor="what-if-days">Time shift</label>
        <span className="ob-field-unit">
          <input id="what-if-days" className="ox-field" type="number" min={0} step={1} value={days} onChange={(e) => setDays(e.target.value)} data-eid="what-if-dialog.days" />
          days
        </span>
        <label htmlFor="what-if-iv">IV shift</label>
        <span className="ob-field-unit">
          <input id="what-if-iv" className="ox-field" type="number" step={1} value={iv} onChange={(e) => setIv(e.target.value)} data-eid="what-if-dialog.iv" />%
        </span>
        <span>Line style</span>
        <Dropdown
          eid="what-if-dialog.style"
          label="Line style"
          value={style}
          options={[
            { value: "dot" as const, label: "Dot" },
            { value: "dash" as const, label: "Dash" },
            { value: "solid" as const, label: "Solid" },
          ]}
          onValueChange={setStyle}
        />
      </div>
    </Shell>
  );
}

type Held = { option: Option; side: "Buy" | "Sell"; size: number };
const FULL = "A spread is 1 to 4 option legs";
const occ = (o: Option) => spell({ Option: o });

/** Add position: the leg set edited in place over one expiry's strikes at a time, Apply posting it once. A spread holds 1
 *  to 4 legs (the kernel's). */
export function AddPosition({ item, expiries, spot, legs, qty, why, onApply, onClose }: { item: string; expiries: Expiry[]; spot: number | null; legs: SpreadLeg[]; qty: number; why: string | null; onApply: (legs: SpreadLeg[], qty: number) => void; onClose: () => void }) {
  const sizes = sizesOf(legs, qty);
  const [held, setHeld] = useState<Held[]>(() => legs.flatMap((leg, i) => (optionOf(leg) ? [{ option: optionOf(leg)!, side: leg.side, size: sizes[i]! }] : [])));
  const [picked, setPicked] = useState<Pick<Expiry, "expiry" | "root"> | null>(() => legs.map(optionOf).find((o) => o !== null) ?? null);
  const [page, setPage] = useState(0);
  // The listing may land after the dialog opens: its first expiry until one is picked.
  const day: Pick<Expiry, "expiry" | "root"> | null = picked ?? expiries[0] ?? null;
  const read = useChain(day && item, day ? everyStrike(day) : undefined);
  const rows = read.data?.rows;
  /** Each strike's call and put, ascending. */
  const strikes = useMemo(() => {
    const by = new Map<number, { call?: ChainRow; put?: ChainRow }>();
    for (const row of rows ?? []) by.set(Number(row.strike), { ...by.get(Number(row.strike)), [row.right]: row });
    return [...by].sort(([a], [b]) => a - b);
  }, [rows]);
  const at = (o: Option) => held.findIndex((h) => occ(h.option) === occ(o));
  const set = (o: Option, side: "Buy" | "Sell" | null, size?: number) =>
    setHeld((was) => {
      const i = was.findIndex((h) => occ(h.option) === occ(o));
      if (side === null) return was.filter((_, k) => k !== i);
      if (i === -1) return [...was, { option: o, side, size: 1 }];
      return was.map((h, k) => (k === i ? { ...h, side, size: size ?? h.size } : h));
    });
  const next = sized(
    held.map((h) => ({ instrument: optionItem(h.option), side: h.side, ratio: 1 })),
    held.map((h) => h.size),
  );
  const full = held.length >= 4;
  const strip = expiries.slice(page * 14, page * 14 + 14);
  const months = strip.reduce<{ month: string; dates: typeof strip }[]>((out, e) => {
    const month = `${MONTHS[Number(e.expiry.slice(5, 7)) - 1]}${e.expiry.slice(0, 4) !== expiries[0]?.expiry.slice(0, 4) ? ` '${e.expiry.slice(2, 4)}` : ""}`;
    if (out.at(-1)?.month === month) out.at(-1)!.dates.push(e);
    else out.push({ month, dates: [e] });
    return out;
  }, []);
  const count = (e: Expiry) => held.filter((h) => keyOf(h.option) === keyOf(e)).length;

  const side = (row: ChainRow | undefined, right: "Call" | "Put") => {
    if (!row) return <div className="ob-add-size" />;
    const o: Option = { root: row.root, expiry: row.expiry, strike: row.strike, right };
    const i = at(o);
    const h = i === -1 ? null : held[i]!;
    return (
      <div className={`ob-add-size${h ? " held" : ""}`} data-eid="edit-option-positions-dialog.size" data-occ={row.contract}>
        <button type="button" className={`ob-sl short${h?.side === "Sell" ? " on" : ""}`} disabled={!h && full} data-tip={!h && full ? FULL : undefined} onClick={() => set(o, "Sell")}>
          Short
        </button>
        <button type="button" className={`ob-sl long${h?.side === "Buy" ? " on" : ""}`} disabled={!h && full} data-tip={!h && full ? FULL : undefined} onClick={() => set(o, "Buy")}>
          Long
        </button>
        <input className="ox-field ob-qty" type="number" min={1} step={1} disabled={!h} value={h ? h.size : 1} onChange={(e) => h && set(o, h.side, Math.max(1, Math.floor(Number(e.target.value) || 1)))} aria-label="Size" />
        {h && (
          <button type="button" className="ox-icon" aria-label="Remove position" data-tip="Remove position" onClick={() => set(o, null)}>
            <Trash2 size={16} strokeWidth={1.75} />
          </button>
        )}
      </div>
    );
  };
  const fig = (row: ChainRow | undefined, key: "delta" | "theo") => (row?.[key] === undefined ? "—" : key === "delta" ? greekText(Number(row.delta)) : price(Number(row.theo)));
  const atSpot = spot === null ? -1 : strikes.findIndex(([k]) => k >= spot);

  return (
    <Shell
      eid="edit-option-positions-dialog"
      heading="Add position"
      className="ob-dlg-add"
      onClose={onClose}
      foot={
        <>
          <Cancel eid="edit-option-positions-dialog" />
          <button type="button" className="sh-btn sh-ok" data-eid="edit-option-positions-dialog.apply" disabled={why !== null || next === null} data-tip={why ?? undefined} onClick={() => next && onApply(next.legs, next.qty)}>
            Apply
          </button>
        </>
      }
    >
      <div className="ob-strip" data-eid="edit-option-positions-dialog.strip">
        {months.map(({ month, dates }) => (
          <div key={month} className="ob-month">
            <span className="ob-month-t">{month}</span>
            <div className="ob-days">
              {dates.map((e) => (
                <button key={keyOf(e)} type="button" className="ob-day" aria-pressed={day !== null && keyOf(e) === keyOf(day)} data-expiry={e.expiry} onClick={() => setPicked(e)}>
                  {Number(e.expiry.slice(8, 10))}
                  {count(e) > 0 && <i className="ob-badge">{count(e)}</i>}
                </button>
              ))}
            </div>
          </div>
        ))}
        {expiries.length > (page + 1) * 14 && (
          <button type="button" className="ox-icon ob-pager" aria-label="Later expiries" data-tip="Later expiries" onClick={() => setPage((p) => p + 1)}>
            <ChevronRight size={16} strokeWidth={1.75} />
          </button>
        )}
      </div>
      <div className="ob-add-sides">
        <span>Calls</span>
        <span>Puts</span>
      </div>
      <div className="ob-add-table">
        <div className="ob-add-row head">
          <span>Delta</span>
          <span>Theo price</span>
          <span className="ob-add-size">Size</span>
          <span className="ob-add-k">Strike</span>
          <span className="ob-add-size">Size</span>
          <span>Theo price</span>
          <span>Delta</span>
        </div>
        {day !== null && !rows && (
          <p className="ox-said" data-eid="edit-option-positions-dialog.reading">
            {read.error ? (read.error instanceof Refused ? refusalLine(read.error.status, read.refusal) : read.error.message) : `Loading ${shortDate(day.expiry)} strikes`}
          </p>
        )}
        {strikes.map(([k, { call, put }], i) => {
          return (
            <div key={k}>
              {i === atSpot && (
                <div className="ob-add-spot" data-eid="edit-option-positions-dialog.spot">
                  {price(spot)}
                </div>
              )}
              <div className="ob-add-row" data-strike={String(k)}>
                <span className={spot !== null && k < spot ? "itm" : undefined}>{fig(call, "delta")}</span>
                <span className={spot !== null && k < spot ? "itm" : undefined}>{fig(call, "theo")}</span>
                {side(call, "Call")}
                <span className="ob-add-k">{strikeText(k)}</span>
                {side(put, "Put")}
                <span className={spot !== null && k > spot ? "itm" : undefined}>{fig(put, "theo")}</span>
                <span className={spot !== null && k > spot ? "itm" : undefined}>{fig(put, "delta")}</span>
              </div>
            </div>
          );
        })}
      </div>
    </Shell>
  );
}

/** Adjust's table: a leg per row, its symbol then `columns`, each a head and its figure. */
function Legs({ legs, columns }: { legs: SpreadLeg[]; columns: [string, (leg: SpreadLeg, i: number) => string][] }) {
  const rows = legs.map((leg, i) => ({ leg, i }));
  return (
    <div className="ob-adj-legs">
      <Table
        dense
        rows={rows}
        rowKey={(row) => occOf(row.leg)}
        empty={null}
        columns={[
          { id: "symbol", header: "Symbol", cell: ({ row }) => occOf(row.original.leg) },
          ...columns.map(([head, figure]) => ({ id: head, header: head, cell: ({ row }: { row: { original: (typeof rows)[number] } }) => figure(row.original.leg, row.original.i), meta: { n: true } })),
        ]}
      />
    </div>
  );
}

type Tab = "prices" | "scale" | "shift";
const PICKS = [
  { id: "current", name: "Current" },
  { id: "best", name: "Best" },
  { id: "worst", name: "Worst" },
  { id: "mid", name: "Mid" },
  { id: "theor", name: "Theo" },
] as const;

/** Adjust positions: Set prices (the net), Scale (the combos), Shift (the strikes), Cancel / Apply. */
export function Adjust({
  answer,
  legs,
  qty,
  net,
  strikesOf,
  why,
  onApply,
  onClose,
}: {
  answer: PayoffAnswer | null;
  legs: SpreadLeg[];
  qty: number;
  net: number | null;
  strikesOf: (leg: SpreadLeg) => number[];
  why: string | null;
  onApply: (patch: { net?: number; qty?: number; legs?: SpreadLeg[] }) => void;
  onClose: () => void;
}) {
  const [tab, setTab] = useState<Tab>("prices");
  const [pick, setPick] = useState<(typeof PICKS)[number]["id"]>("current");
  const [scale, setScale] = useState("1");
  const [shift, setShift] = useState("0");
  const k = Math.floor(Number(scale));
  const n = Math.trunc(Number(shift));
  const shifted = legs.map((leg) => shiftedLeg(leg, Number.isFinite(n) ? n : 0, strikesOf(leg)));
  const priced = answer ? priceOf(pick, answer, net) : null;
  const rowOf = (leg: SpreadLeg) => answer?.legs.find((one) => spell(one.instrument) === occOf(leg))?.row;
  const sizes = sizesOf(legs, qty);
  const ready = tab === "prices" ? priced !== null && pick !== "current" : tab === "scale" ? k >= 1 && k !== 1 : n !== 0 && shifted.every((leg) => leg !== null);
  const apply = () => onApply(tab === "prices" ? { net: priced! } : tab === "scale" ? { qty: qty * k } : { legs: shifted as SpreadLeg[] });
  const num = (v: string | undefined) => (v === undefined ? "—" : price(Number(v)));

  return (
    <Shell
      eid="adjust-dialog"
      heading="Adjust positions"
      className="ob-dlg-adjust"
      onClose={onClose}
      foot={
        <>
          <Cancel eid="adjust-dialog" />
          <button type="button" className="sh-btn sh-ok" data-eid="adjust-dialog.apply" disabled={why !== null || !ready} data-tip={why ?? undefined} onClick={apply}>
            Apply
          </button>
        </>
      }
    >
      <Tabs.Root className="ob-adjust" value={tab} onValueChange={(next: Tab) => setTab(next)}>
        <Tabs.List className="ob-tabs" aria-label="Adjust by" activateOnFocus>
          {(
            [
              ["prices", "Set prices"],
              ["scale", "Scale"],
              ["shift", "Shift"],
            ] as const
          ).map(([id, name]) => (
            <Tabs.Tab key={id} value={id} className="ob-tab">
              {name}
            </Tabs.Tab>
          ))}
        </Tabs.List>
        {tab === "prices" && (
          <>
            <div className="ox-track ob-picks" role="radiogroup" aria-label="Prices">
              {PICKS.map((one) => (
                <button key={one.id} type="button" role="radio" className="ox-seg" aria-checked={pick === one.id} onClick={() => setPick(one.id)}>
                  {one.name}
                </button>
              ))}
            </div>
            <Legs
              legs={legs}
              columns={[
                ["Size", (_, i) => String(sizes[i])],
                ["Bid", (leg) => num(rowOf(leg)?.bid)],
                ["Mid", (leg) => num(rowOf(leg)?.mid)],
                ["Ask", (leg) => num(rowOf(leg)?.ask)],
                ["Theo", (leg) => num(rowOf(leg)?.theo)],
              ]}
            />
            <p className="ob-adj-net" data-eid="adjust-dialog.net">
              Net {priced === null ? "—" : `${priced < 0 ? "credit" : "debit"} ${price(Math.abs(priced))}`}
            </p>
          </>
        )}
        {tab === "scale" && (
          <>
            <label className="ob-adj-by">
              Scale sizes by
              <input className="ox-field" type="number" min={1} step={1} value={scale} onChange={(e) => setScale(e.target.value)} data-eid="adjust-dialog.scale" />
            </label>
            <Legs
              legs={legs}
              columns={[
                ["Size", (_, i) => String(sizes[i])],
                ["Scaled size", (_, i) => (k >= 1 ? String(sizes[i]! * k) : "—")],
              ]}
            />
          </>
        )}
        {tab === "shift" && (
          <>
            <label className="ob-adj-by">
              Shift strikes by
              <input className="ox-field" type="number" step={1} value={shift} onChange={(e) => setShift(e.target.value)} data-eid="adjust-dialog.shift" />
            </label>
            <Legs
              legs={legs}
              columns={[
                ["Strike", (leg) => strikeText(Number(optionOf(leg)?.strike))],
                ["New strike", (_, i) => (shifted[i] ? strikeText(Number(optionOf(shifted[i]!)?.strike)) : "—")],
              ]}
            />
          </>
        )}
      </Tabs.Root>
    </Shell>
  );
}
