// The builder's presets: "Strategies for <underlying>",
// the underlying, Market outlook and Strategy type filters, Build from scratch, then each group's cards in a row that
// scrolls sideways: a payoff thumbnail off the preset's `vertices` (green profit, red loss, spot dashed), its name, its
// description where it has one, its outlook tag. A card stages its legs on the draft (`draft/stage`, one post); a setup
// holding shares, or one the chain lists no strike for, is disabled with the kernel's `note`.
import { useState } from "react";
import { Act, INDICATIVE, Refused, refusalLine, SourceMark, textOf, trackTerms } from "@taji/plugin";
import { ChevronLeft, Dropdown, type SpreadLeg } from "@taji/plugin/kit";
import { DESCRIPTIONS, type useDraftDoor } from "./door";
import type { Pair } from "./legs";
import { Underlying } from "./parts";

export type Preset = { id: string; name: string; group: string; outlook: string; legs: SpreadLeg[] | null; net: string | null; payoff: { vertices: Pair[] } | null; note: string | null };
export type PresetsAnswer = { underlying: string; provider: string | null; feed: "opra" | "indicative" | "delayed" | null; spot: string; expiry: string; presets: Preset[] };

const OUTLOOKS = [
  { id: "all", name: "All" },
  { id: "bullish", name: "Bullish" },
  { id: "slightly_bullish", name: "Slightly bullish" },
  { id: "bearish", name: "Bearish" },
  { id: "slightly_bearish", name: "Slightly bearish" },
  { id: "either_direction", name: "Either direction" },
  { id: "range_bound", name: "Range bound" },
  { id: "near_strike", name: "Near strike" },
];
/** The groups in the order, with the lines each has. */
const GROUPS = [
  { id: "directional", name: "Directional", line: "Bet that the stock price will go up or down." },
  { id: "income", name: "Income", line: "Earn premium by selling options." },
  { id: "volatility", name: "Volatility", line: null },
  { id: "neutral", name: "Neutral", line: null },
  { id: "hedging", name: "Hedging", line: null },
];
const TYPES = [{ id: "all", name: "All" }, ...GROUPS.map(({ id, name }) => ({ id, name }))];
/** The builder's one line under its title, on the home and the presets. */
export const INTRO = "Pick a ready-made strategy and adjust it, or build one from scratch.";
const tone = (outlook: string) => (outlook.endsWith("bullish") ? "up" : outlook.endsWith("bearish") ? "down" : "grey");

/** A Dropdown whose face leads with its grey label. */
function LabelledDropdown({ eid, label, value, items, onPick }: { eid: string; label: string; value: string; items: { id: string; name: string }[]; onPick: (id: string) => void }) {
  return (
    <Dropdown
      className="ox-filter"
      eid={`options.builder.${eid}`}
      listEid={`options.pop.${eid}`}
      caption={label}
      label={label}
      value={value}
      face={
        <>
          <span className="ox-l">{label}</span> {items.find((one) => one.id === value)!.name}
        </>
      }
      options={items.map((one) => ({ value: one.id, label: one.name }))}
      onValueChange={onPick}
    />
  );
}

/** A card's thumbnail: the preset's payoff at expiry, profit filled green and loss red, spot dashed. */
function Thumb({ id, vertices, spot }: { id: string; vertices: Pair[]; spot: number }) {
  const [W, H] = [218, 122];
  const pts = vertices.map(([x, y]) => [Number(x), Number(y)] as const);
  const [x0, x1] = [pts[0]![0], pts.at(-1)![0]];
  const ys = pts.map(([, y]) => y);
  const top = Math.max(1, ...ys.map(Math.abs));
  const px = (x: number) => ((x - x0) / (x1 - x0 || 1)) * W;
  const py = (y: number) => H / 2 - (y / top) * (H / 2 - 8);
  const line = pts.map(([x, y]) => `${px(x)},${py(y)}`).join(" ");
  const fill = `0,${H / 2} ${line} ${W},${H / 2}`;
  const [up, down] = [`ob-thumb-up-${id}`, `ob-thumb-down-${id}`];
  return (
    <svg className="ob-thumb" viewBox={`0 0 ${W} ${H}`} width={W} height={H} aria-hidden="true">
      <clipPath id={up}>
        <rect x={0} y={0} width={W} height={H / 2} />
      </clipPath>
      <clipPath id={down}>
        <rect x={0} y={H / 2} width={W} height={H / 2} />
      </clipPath>
      <polygon className="ob-gain" points={fill} clipPath={`url(#${up})`} />
      <polygon className="ob-loss" points={fill} clipPath={`url(#${down})`} />
      {spot > x0 && spot < x1 && <line className="ob-spot" x1={px(spot)} x2={px(spot)} y1={0} y2={H} />}
      <polyline className="ob-exp up" points={line} clipPath={`url(#${up})`} />
      <polyline className="ob-exp down" points={line} clipPath={`url(#${down})`} />
    </svg>
  );
}

export default function BuilderPresets({
  underlying: item,
  read,
  door,
  onBack,
  onUnderlying,
  onScratch,
  onStaged,
}: {
  /** The underlying's item. */
  underlying: string;
  read: { data: PresetsAnswer | undefined; error: Error | null };
  door: ReturnType<typeof useDraftDoor>;
  onBack: () => void;
  onUnderlying: (item: string) => void;
  onScratch: () => void;
  onStaged: (id: string, name: string) => void;
}) {
  const underlying = textOf(item);
  const [outlook, setOutlook] = useState("all");
  const [type, setType] = useState("all");
  const [busy, setBusy] = useState(false);
  const [said, setSaid] = useState<string | null>(null);
  const answer = read.data;
  const stage = async (preset: Preset) => {
    if (!answer || !preset.legs || busy) return;
    setBusy(true);
    setSaid(null);
    const refused = await door.post("stage", { symbol: item, spot: answer.spot, legs: preset.legs, ...trackTerms() });
    setBusy(false);
    if (refused === null) onStaged(preset.id, preset.name);
    else setSaid(refused);
  };
  const shown = (answer?.presets ?? []).filter((p) => (outlook === "all" || p.outlook === outlook) && (type === "all" || p.group === type));

  return (
    <div className="ob-presets" data-eid="options.builder.presets">
      <div className="ob-head">
        <button type="button" className="ox-btn ob-back" aria-label="Back" data-tip="Back" data-eid="options.builder.back" onClick={onBack}>
          <ChevronLeft size={16} strokeWidth={1.75} />
        </button>
        <h3 className="ob-title">Strategies for {underlying}</h3>
      </div>
      <p className="ob-line">{INTRO}</p>
      <div className="ox-filters ob-filters">
        <Underlying underlying={item} onUnderlying={onUnderlying} eid="options.builder.underlying" />
        <LabelledDropdown eid="outlook" label="Market outlook" value={outlook} items={OUTLOOKS} onPick={setOutlook} />
        <LabelledDropdown eid="type" label="Strategy type" value={type} items={TYPES} onPick={setType} />
      </div>
      {answer && <SourceMark eid="options.builder.source" product="chains" item={item} by={[answer.provider]} delay={answer.feed === "delayed" ? { provider: answer.provider, delay_s: null } : null} />}
      {answer?.feed === "indicative" && (
        <p className="ox-note" data-eid="options.builder.indicative">
          {INDICATIVE}
        </p>
      )}
      {said && <p className="ox-said">{said}</p>}
      <div className="ob-scratch">
        <b>Build from scratch</b>
        <span>Start with an empty canvas and shape the strategy your way.</span>
        <Act variant="safe" eid="options.builder.scratch" onClick={onScratch}>
          Get started
        </Act>
      </div>
      {read.error && <p className="ox-said">{read.error instanceof Refused ? refusalLine(read.error.status, read.error.body) : read.error.message}</p>}
      {answer &&
        GROUPS.map((group) => {
          const cards = shown.filter((p) => p.group === group.id);
          if (cards.length === 0) return null;
          return (
            <section key={group.id} className="ob-group" data-eid="options.builder.group" data-group={group.id}>
              <h4 className="ob-group-t">{group.name}</h4>
              {group.line && <p className="ob-line">{group.line}</p>}
              <div className="ob-cards">
                {cards.map((preset) => {
                  const why = preset.legs === null ? (preset.note ?? "Not laid on this chain") : door.why;
                  return (
                    <button
                      key={preset.id}
                      type="button"
                      className="ob-card"
                      data-eid="options.builder.card"
                      data-preset={preset.id}
                      disabled={why !== null || busy}
                      data-tip={why ?? undefined}
                      onClick={() => void stage(preset)}
                    >
                      {preset.payoff && (
                        <span className="ob-thumb-box">
                          <Thumb id={preset.id} vertices={preset.payoff.vertices} spot={Number(answer.spot)} />
                        </span>
                      )}
                      <b className="ob-card-name">{preset.name}</b>
                      {DESCRIPTIONS[preset.id] && <span className="ob-card-line">{DESCRIPTIONS[preset.id]}</span>}
                      <span className={`ob-tag ${tone(preset.outlook)}`}>{OUTLOOKS.find((o) => o.id === preset.outlook)?.name ?? preset.outlook}</span>
                    </button>
                  );
                })}
              </div>
            </section>
          );
        })}
    </div>
  );
}
