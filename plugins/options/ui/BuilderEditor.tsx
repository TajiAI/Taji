// The builder's draft editor: ‹ Back, the name and its description; the
// metrics strip (Net cost, Max loss, Max profit, Win rate, Breakeven, Lot size, Underlying price, the position's
// greeks), What-if and Greek, the payoff chart, the legs table (Strike, Type, Expiration, S/L, Size, Price; a leg's
// details, Hide position, Remove position), Add position and Adjust positions, then Create strategy and Cancel. Every
// figure is `options/payoff`'s for the draft's legs; every edit posts `draft/edit` (the last leg removed, or Cancel,
// `draft/clear`). A dialog the account or stage moved under closes unsent, saying so. The chain is read by expiry: the
// listing, then every strike of each leg's.
import { useEffect, useRef, useState } from "react";
import { Act, INDICATIVE, Logo, read as readNow, Refused, refusalLine, SourceMark, TAJI, textOf, trackTerms, Updown, useChain, useChainEach, usePin, usePinnedNode, useScrollRegion, type DraftVerb, type Expiry } from "@taji/plugin";
import { Camera, ChevronLeft, Dropdown, enter, Eye, EyeOff, Float, Info, Menu, NOT_YET, Pencil, Plus, Popover, Settings, Trash2, useScoped, X, type DraftNode, type SpreadLeg } from "@taji/plugin/kit";
import BuilderChart, { greekFigure } from "./BuilderChart";
import { AddPosition, Adjust, WhatIfDialog } from "./BuilderDialogs";
import type { useDraftDoor } from "./door";
import { keyOf, lateOf } from "./chain";
import { Title } from "./Filters";
import { BASE_WHAT_IFS, draftKey, GREEKS, greekName, netOf, notSent, occOf, optionItem, optionOf, payoffPath, signedNet, sized, sizesOf, whatIfName, type Asked, type Greek, type PayoffAnswer, type WhatIf } from "./legs";
import { everyStrike, greek as greekText, LISTING, money, pct, price, shortDate, strikeText, workedOut } from "./model";
import { DetailRows, Dte } from "./parts";
import { seriesText } from "./surface";

type Dialog = ({ kind: "add" | "adjust" } & Asked) | { kind: "whatif"; was: WhatIf | null };
const NAMES = { add: "Add position", adjust: "Adjust positions" } as const;
/** A leg's figures the kernel works out where its provider states none. */
const MODELLED = ["iv", "delta", "theo", "gamma", "vega", "theta", "rho"];
/** No leg hidden. */
const SHOWN: ReadonlySet<number> = new Set();
/** A refused read in the kernel's words; `refusal` the body a chain read names. */
const wordsOf = (error: Error, refusal?: unknown) => (error instanceof Refused ? refusalLine(error.status, refusal ?? error.body) : error.message);

export default function BuilderEditor({
  underlying: item,
  legs,
  draft,
  door,
  name,
  description,
  onBack,
  onCancelled,
}: {
  underlying: string;
  legs: SpreadLeg[];
  draft: DraftNode | null;
  door: ReturnType<typeof useDraftDoor>;
  name: string;
  description: string | null;
  onBack: () => void;
  onCancelled: () => void;
}) {
  const [whatIfs, setWhatIfs] = useState<WhatIf[]>(BASE_WHAT_IFS);
  const [greek, setGreek] = useState<Greek | null>(null);
  // A leg removed shifts the indexes: Hide position is per leg set.
  const [hidden, setHidden] = useScoped(legs.length, SHOWN);
  const [dialog, setDialog] = useState<Dialog | null>(null);
  const underlying = textOf(item);
  const [said, setSaid] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [search, setSearch] = useState("");

  const qty = Number(draft?.qty ?? 1) || 1;
  const net = legs.length ? signedNet(draft?.net) : null;
  const path = payoffPath(legs, hidden, draft?.qty ?? null, net, whatIfs, greek);
  const pin = usePin("chains");
  const read = usePinnedNode<PayoffAnswer>("chains", path);
  const answer = path ? (read.data ?? null) : null;
  const listed = useChain(item, LISTING);
  const listing = listed.data;
  /** An Expiration pick waiting on its expiry's strikes, and what it was picked over. */
  const [moving, setMoving] = useState<({ leg: number; to: Pick<Expiry, "expiry" | "root"> } & Asked) | null>(null);
  const held = legs.map((leg) => optionOf(leg)!);
  const dates = [...held, ...(moving ? [moving.to] : [])].filter((one, i, all) => all.findIndex((other) => keyOf(other) === keyOf(one)) === i);
  // With no leg the first listed expiry is read, for its spot: a listing may state none (Schwab, IBKR, Yahoo).
  const asks = dates.length > 0 ? dates : (listing?.expiries ?? []).slice(0, 1);
  const reads = useChainEach(item, asks.map(everyStrike));
  const bodies = reads.map((one) => one.data);
  const rows = bodies.flatMap((body) => body?.rows ?? []);

  // The account, stage or draft moved under a dialog that writes: it closes unsent, saying why; its Apply asks again.
  const now: Asked = { account: door.account, stage: door.stage, draft: draftKey(legs, qty, net) };
  const latest = useRef(now);
  latest.current = now;
  const moved = (d: Dialog) => (d.kind === "whatif" ? null : notSent(d, latest.current, NAMES[d.kind]));
  useEffect(() => {
    const why = dialog && moved(dialog);
    if (why) {
      setDialog(null);
      setSaid(why);
    }
  });
  /** Apply's own check: closes, and refuses with the words when anything moved since the dialog opened. */
  const applied = (d: Dialog) => {
    setDialog(null);
    const why = moved(d);
    if (why) setSaid(why);
    return why === null;
  };
  // Set prices prices the whole draft, hidden legs included, off a quote read fresh at each opening.
  const [priced, setPriced] = useState<PayoffAnswer | null>(null);
  const asking = useRef(0);
  const openAdjust = () => {
    const n = ++asking.current;
    setPriced(null);
    const whole = pin(payoffPath(legs, new Set(), draft?.qty ?? null, net, [], null));
    if (whole)
      void readNow(whole).then(
        (answer) => n === asking.current && setPriced(answer as PayoffAnswer),
        (error: unknown) => n === asking.current && setSaid(error instanceof Refused ? refusalLine(error.status, error.body) : String(error)),
      );
    setDialog({ kind: "adjust", ...now });
  };
  const spot = [...bodies, listing].find((body) => body?.spot != null)?.spot ?? null;
  const noSpot = legs.length === 0 && spot === null ? `No spot for ${underlying}` : null;

  const write = async (act: DraftVerb, patch: Record<string, unknown>) => {
    if (busy) return;
    setBusy(true);
    setSaid(null);
    const refused = await door.post(act, patch);
    setBusy(false);
    if (refused) setSaid(refused);
    return refused;
  };
  const edit = (next: SpreadLeg[], combos = qty) =>
    next.length === 0
      ? write("clear", {})
      : legs.length === 0
        ? spot === null
          ? setSaid(`Not sent: no spot for ${underlying}`)
          : write("stage", { symbol: item, spot: spot.toFixed(2), legs: next, qty: String(combos), ...trackTerms() })
        : write("edit", { rev: draft?.rev, legs: next, ...(combos === qty ? {} : { qty: String(combos) }) });
  const off = door.why !== null || busy || moving !== null;
  const why = door.why ?? undefined;

  const expiries = listing?.expiries ?? [];
  const strikesOf = (leg: SpreadLeg, on: Pick<Expiry, "expiry" | "root"> = optionOf(leg)!) =>
    [...new Set(rows.filter((r) => keyOf(r) === keyOf(on) && r.right === optionOf(leg)?.right.toLowerCase()).map((r) => Number(r.strike)))].sort((a, b) => a - b);
  const rowOf = (leg: SpreadLeg) => rows.find((r) => r.contract === occOf(leg));
  const withOption = (leg: SpreadLeg, patch: Partial<NonNullable<ReturnType<typeof optionOf>>>): SpreadLeg => ({ ...leg, instrument: optionItem({ ...optionOf(leg)!, ...patch }) });
  // A picked expiry's strikes landed: the leg moves to the one nearest its own, unless the draft moved meanwhile.
  useEffect(() => {
    const landed = moving && reads[asks.findIndex((one) => keyOf(one) === keyOf(moving.to))];
    if (!moving || !landed || (!landed.data && !landed.error)) return;
    setMoving(null);
    const why = notSent(moving, latest.current, "Expiration");
    if (why) return setSaid(why);
    if (!landed.data) return setSaid(wordsOf(landed.error!, landed.refusal));
    const strike = Number(optionOf(legs[moving.leg]!)!.strike);
    const near = strikesOf(legs[moving.leg]!, moving.to).reduce<number | null>((best, k) => (best === null || Math.abs(k - strike) < Math.abs(best - strike) ? k : best), null);
    void edit(legs.map((one, k) => (k === moving.leg ? withOption(one, { expiry: moving.to.expiry, root: moving.to.root, strike: String(near ?? strike) }) : one)));
  });
  const sizes = sizesOf(legs, qty);
  const resize = (i: number, size: number) => {
    const next = sized(legs, sizes.map((n, k) => (k === i ? size : n)));
    if (next) void edit(next.legs, next.qty);
  };

  const p = answer?.payoff;
  const scrolls = useScrollRegion<HTMLDivElement>("Strategy metrics");
  const metric = (label: string, value: string, tone?: "up" | "down", unit?: string) => (
    <div className="ob-metric" key={label}>
      <span>{label}</span>
      <b className={tone}>
        {value}
        {unit && <small> {unit}</small>}
      </b>
    </div>
  );
  const metrics = answer && p && (
    <div className="ob-metrics" data-eid="options.builder.metrics" {...scrolls}>
      {metric("Net cost", money(Number(answer.net_cost)))}
      {metric("Max loss", p.max_loss === null ? "−∞" : money(-Number(p.max_loss)), "down")}
      {metric("Max profit", p.max_gain === null ? "∞" : money(Number(p.max_gain)), "up")}
      {metric("Win rate", p.win_rate === null ? "—" : pct(Number(p.win_rate)))}
      {metric("Breakeven", p.breakevens.length ? p.breakevens.map((b) => strikeText(Math.round(Number(b) * 100) / 100)).join(", ") : "—")}
      {metric("Lot size", answer.multiplier)}
      {metric("Underlying price", answer.spot === null ? "—" : price(Number(answer.spot)), undefined, "USD")}
      {GREEKS.map((g) => metric(greekName(g), p.greeks ? greekFigure(g, Number(p.greeks[g])) : "—"))}
    </div>
  );

  const shownIfs = whatIfs.filter((w) => whatIfName(w).toLowerCase().includes(search.toLowerCase()));
  const whatIfMenu = (
    <Popover.Root onOpenChange={() => setSearch("")}>
      <Popover.Trigger className="select ox-filter" data-eid="options.builder.whatif">
        <span className="select-v">What-if</span>
        <Updown />
      </Popover.Trigger>
      <Popover.Portal>
        <Popover.Positioner className="presets-layer" side="bottom" align="start" sideOffset={4}>
          <Popover.Popup className="ox-pop" data-eid="options.pop.whatif" render={(props) => <Float {...props} />}>
            <Title>What-if</Title>
            <input className="ox-field ox-search" aria-label="Search" placeholder="Search" value={search} onChange={(e) => setSearch(e.target.value)} />
            <div className="ox-caption">Base</div>
            {shownIfs.map((w) => (
              <div key={w.id} className="ob-if-row">
                <label className="ox-check">
                  <input type="checkbox" checked={w.on} onChange={(e) => setWhatIfs((all) => all.map((one) => (one.id === w.id ? { ...one, on: e.target.checked } : one)))} />
                  <span>{whatIfName(w)}</span>
                </label>
                <button type="button" className="ox-icon" aria-label={`Edit ${whatIfName(w)}`} data-tip="Edit" onClick={() => setDialog({ kind: "whatif", was: w })}>
                  <Pencil size={16} strokeWidth={1.75} />
                </button>
                <button type="button" className="ox-icon" aria-label={`Remove ${whatIfName(w)}`} data-tip="Remove" onClick={() => setWhatIfs((all) => all.filter((one) => one.id !== w.id))}>
                  <Trash2 size={16} strokeWidth={1.75} />
                </button>
              </div>
            ))}
            <hr className="ox-rule" />
            <button type="button" className="ox-item" data-eid="options.builder.whatif.add" onClick={() => setDialog({ kind: "whatif", was: null })}>
              <Plus size={16} strokeWidth={1.75} />
              Add what-if…
            </button>
          </Popover.Popup>
        </Popover.Positioner>
      </Popover.Portal>
    </Popover.Root>
  );
  const greekMenu = greek ? (
    <span className="select ob-greek-chip" data-eid="options.builder.greek">
      <span className="select-v">{greekName(greek)}</span>
      <button type="button" className="ox-icon" aria-label={`Clear ${greekName(greek)}`} data-tip="Clear" onClick={() => setGreek(null)}>
        <X size={16} strokeWidth={1.75} />
      </button>
    </span>
  ) : (
    <Menu.Root>
      <Menu.Trigger className="select ox-filter" data-eid="options.builder.greek">
        <span className="select-v">Greek</span>
        <Updown />
      </Menu.Trigger>
      <Menu.Portal>
        <Menu.Positioner className="presets-layer" side="bottom" align="start" sideOffset={4}>
          <Menu.Popup className="ox-pop ox-menu" data-eid="options.pop.greek" render={(props) => <Float {...props} />}>
            <Title>Greek</Title>
            {GREEKS.map((g) => (
              <Menu.Item key={g} className="ox-item" onClick={() => setGreek(g)}>
                {greekName(g)}
              </Menu.Item>
            ))}
          </Menu.Popup>
        </Menu.Positioner>
      </Menu.Portal>
    </Menu.Root>
  );

  const details = (leg: SpreadLeg) => {
    const row = rowOf(leg);
    const dte = expiries.find((e) => keyOf(e) === keyOf(optionOf(leg)!))?.dte;
    const n = (v: string | undefined, d = 2) => (v === undefined ? "—" : greekText(Number(v), d));
    const items: [string, string][] = [
      ["IV", row?.iv === undefined ? "—" : pct(Number(row.iv))],
      ["P&L", "—"],
      ["Delta", n(row?.delta)],
      ["Theo", n(row?.theo)],
      ["Bid", n(row?.bid)],
      ["Ask", n(row?.ask)],
      ["Gamma", n(row?.gamma, 3)],
      ["Vega", n(row?.vega)],
      ["Theta", n(row?.theta)],
      ["Rho", n(row?.rho, 3)],
    ];
    return (
      <Popover.Root>
        <Popover.Trigger className="ox-icon" aria-label="Show leg details" data-tip="Show leg details">
          <Info size={16} strokeWidth={1.75} />
        </Popover.Trigger>
        <Popover.Portal>
          <Popover.Positioner className="presets-layer" side="top" align="end" sideOffset={4}>
            <Popover.Popup className="ox-pop ob-leg-pop" data-eid="options.builder.leg.details" render={(props) => <Float {...props} />}>
              <div className="ob-leg-head">
                <b>{occOf(leg)}</b>
                {dte !== undefined && <Dte dte={dte} />}
              </div>
              <DetailRows items={items} />
            </Popover.Popup>
          </Popover.Positioner>
        </Popover.Portal>
      </Popover.Root>
    );
  };

  const lotSize = answer ? `Options contracts lot size is ${answer.multiplier}` : "Options contracts lot size is the contract's multiplier";
  const table = (
    <div className="ob-legs" data-eid="options.builder.legs">
      <div className="ob-leg head">
        <span>Strike</span>
        <span>Type</span>
        <span>Expiration</span>
        <span>S/L</span>
        <span>
          Size{" "}
          <button type="button" className="ob-size-tip" aria-label={lotSize} data-tip={lotSize}>
            <Info size={14} strokeWidth={1.75} />
          </button>
        </span>
        <span>Price</span>
        <span />
      </div>
      {legs.map((leg, i) => {
        const option = optionOf(leg)!;
        const strikes = strikesOf(leg);
        const row = rowOf(leg);
        return (
          <div key={`${occOf(leg)}-${i}`} className={`ob-leg${hidden.has(i) ? " off" : ""}`} data-eid="options.builder.leg" data-occ={occOf(leg)}>
            <Dropdown
              label="Strike"
              value={option.strike}
              disabled={off}
              tip={why}
              options={(strikes.length ? strikes : [Number(option.strike)]).map((k) => ({ value: String(k), label: strikeText(k) }))}
              onValueChange={(strike) => void edit(legs.map((one, k) => (k === i ? withOption(one, { strike }) : one)))}
            />
            <button type="button" className="ob-type" data-eid="options.builder.leg.type" disabled={off} data-tip={why} onClick={() => void edit(legs.map((one, k) => (k === i ? withOption(one, { right: option.right === "Call" ? "Put" : "Call" }) : one)))}>
              {option.right}
            </button>
            <Dropdown
              label="Expiration"
              value={keyOf(moving?.leg === i ? moving.to : option)}
              disabled={off}
              tip={why}
              options={(expiries.length ? expiries : [option]).map((e) => ({ value: keyOf(e), label: seriesText(e, expiries, shortDate) }))}
              onValueChange={(key) => (setSaid(null), setMoving({ leg: i, to: expiries.find((e) => keyOf(e) === key) ?? option, ...now }))}
            />
            <button type="button" className={`ob-sl ${leg.side === "Buy" ? "long" : "short"} on`} data-eid="options.builder.leg.side" disabled={off} data-tip={why} onClick={() => void edit(legs.map((one, k) => (k === i ? { ...one, side: one.side === "Buy" ? "Sell" : "Buy" } : one)))}>
              {leg.side === "Buy" ? "Long" : "Short"}
            </button>
            <input
              key={sizes[i]}
              className="ox-field ob-qty"
              type="number"
              min={1}
              step={1}
              aria-label="Size"
              defaultValue={sizes[i]}
              disabled={off}
              data-tip={why}
              onKeyDown={(e) => enter(e) && e.currentTarget.blur()}
              onBlur={(e) => {
                const size = Math.floor(Number(e.currentTarget.value));
                if (size >= 1 && size !== sizes[i]) resize(i, size);
                else e.currentTarget.value = String(sizes[i]);
              }}
            />
            <input className="ox-field ob-price" aria-label="Price" readOnly disabled value={row?.mid === undefined ? "—" : price(Number(row.mid))} data-tip="The draft holds one net: Adjust positions › Set prices sets it" />
            <span className="ob-leg-acts">
              {details(leg)}
              <button type="button" className="ox-icon" data-eid="options.builder.leg.hide" aria-label={hidden.has(i) ? "Show position" : "Hide position"} data-tip={hidden.has(i) ? "Show position" : "Hide position"} onClick={() => setHidden((was) => new Set(was.has(i) ? [...was].filter((k) => k !== i) : [...was, i]))}>
                {hidden.has(i) ? <EyeOff size={16} strokeWidth={1.75} /> : <Eye size={16} strokeWidth={1.75} />}
              </button>
              <button type="button" className="ox-icon" aria-label="Remove position" data-eid="options.builder.leg.remove" disabled={off} data-tip={off ? why : "Remove position"} onClick={() => void edit(legs.filter((_, k) => k !== i))}>
                <Trash2 size={16} strokeWidth={1.75} />
              </button>
            </span>
          </div>
        );
      })}
    </div>
  );

  const refused = read.error && wordsOf(read.error);
  // The chain's first refusal, but not where the payoff's line says it too, nor a pin not linked, which the pane says.
  const unread = [listed, ...reads].find((one) => one.error);
  const unlinked = (unread?.refusal as { error?: unknown } | null | undefined)?.error === "not_linked";
  const chainSaid = unread?.error && !unlinked ? wordsOf(unread.error, unread.refusal) : null;
  const line = said ?? (moving ? `Loading ${seriesText(moving.to, expiries, shortDate)} strikes` : chainSaid === refused ? null : chainSaid);
  return (
    <div className="ob-editor" data-eid="options.builder.editor">
      <div className="ob-scroll">
        <div className="ob-head">
          <button type="button" className="ox-btn ob-back" aria-label="Back" data-tip="Back" data-eid="options.builder.back" onClick={onBack}>
            <ChevronLeft size={16} strokeWidth={1.75} />
          </button>
          <Logo symbol={underlying} cls="equity" size={24} />
          <h3 className="ob-title">{name}</h3>
          <button type="button" className="ox-icon" aria-label="Rename" data-eid="options.builder.rename" data-tip={NOT_YET} disabled>
            <Pencil size={16} strokeWidth={1.75} />
          </button>
        </div>
        {description && <p className="ob-line ob-desc">{description}</p>}
        {legs.length > 0 && (
          <SourceMark
            eid="options.builder.source"
            product="chains"
            item={item}
            by={[answer?.provider, ...bodies.map((body) => body?.provider), legs.some((leg) => workedOut(rowOf(leg), MODELLED)) ? TAJI : null]}
            delay={answer?.delayed ? { provider: answer.provider, delay_s: answer.delay_s } : lateOf(bodies)}
          />
        )}
        {answer?.feed === "indicative" && (
          <p className="ox-note" data-eid="options.builder.indicative">
            {INDICATIVE}
          </p>
        )}
        {legs.length === 0 ? (
          <div className="ob-empty" data-eid="options.builder.empty">
            <h3 className="ob-home-t">No positions in this strategy</h3>
            <p className="ob-home-l">Add a position to see potential profit and loss on the chart.</p>
          </div>
        ) : (
          <>
            {metrics}
            <div className="ob-controls">
              {whatIfMenu}
              {greekMenu}
              <span className="ox-fill" />
              <button type="button" className="ox-btn" aria-label="Take a snapshot" data-eid="options.builder.snapshot" data-tip={NOT_YET} disabled>
                <Camera size={16} strokeWidth={1.75} />
              </button>
              <button type="button" className="ox-btn" aria-label="Settings…" data-eid="options.builder.settings" data-tip={NOT_YET} disabled>
                <Settings size={16} strokeWidth={1.75} />
              </button>
            </div>
            {refused ? (
              <p className="ox-said">{refused}</p>
            ) : answer ? (
              <BuilderChart answer={answer} whatIfs={whatIfs} greek={greek} height={260} eid="options.builder.chart" />
            ) : path === null ? (
              <p className="ox-said">Every position is hidden</p>
            ) : null}
            {table}
          </>
        )}
        <Act className="ob-wide" eid="options.builder.add" disabled={off || noSpot !== null} data-tip={why ?? noSpot ?? undefined} onClick={() => setDialog({ kind: "add", ...now })}>
          <Plus size={16} strokeWidth={1.75} />
          Add position
        </Act>
        {legs.length > 0 && (
          <Act className="ob-wide" eid="options.builder.adjust" disabled={off} data-tip={why} onClick={openAdjust}>
            Adjust positions
          </Act>
        )}
        {line && (
          <p className="ox-said" data-eid="options.builder.said">
            {line}
          </p>
        )}
      </div>
      <div className="ob-foot">
        <Act variant="safe" className="ob-full" eid="options.builder.save" disabled data-tip={NOT_YET}>
          Create strategy
        </Act>
        <Act
          className="ob-full"
          eid="options.builder.cancel"
          disabled={legs.length > 0 && off}
          data-tip={legs.length > 0 ? why : undefined}
          onClick={async () => {
            if (legs.length === 0 || (await write("clear", {})) === null) onCancelled();
          }}
        >
          Cancel
        </Act>
      </div>
      {dialog?.kind === "whatif" && (
        <WhatIfDialog
          was={dialog.was}
          onClose={() => setDialog(null)}
          onSave={(w) => {
            setWhatIfs((all) => (dialog.was ? all.map((one) => (one.id === dialog.was!.id ? { ...one, ...w } : one)) : [...all, { ...w, id: Math.max(0, ...all.map((one) => one.id)) + 1, on: true }]));
            setDialog(null);
          }}
        />
      )}
      {dialog?.kind === "add" && (
        <AddPosition
          item={item}
          expiries={listing?.expiries ?? []}
          spot={spot}
          legs={legs}
          qty={qty}
          why={door.why}
          onClose={() => setDialog(null)}
          onApply={(next, combos) => {
            if (applied(dialog)) void edit(next, combos);
          }}
        />
      )}
      {dialog?.kind === "adjust" && (
        <Adjust
          answer={priced}
          legs={legs}
          qty={qty}
          net={net}
          strikesOf={(leg) => strikesOf(leg)}
          why={door.why}
          onClose={() => setDialog(null)}
          onApply={(patch) => {
            if (!applied(dialog)) return;
            if (patch.net !== undefined) void write("edit", { rev: draft?.rev, net: netOf(patch.net) });
            else if (patch.qty !== undefined) void write("edit", { rev: draft?.rev, qty: String(patch.qty) });
            else if (patch.legs) void edit(patch.legs);
          }}
        />
      )}
    </div>
  );
}
