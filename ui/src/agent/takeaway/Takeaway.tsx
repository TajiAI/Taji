// The agent's surface over the shown Desk, from its chat. While a turn runs and the conversation is not shown, the working
// card (`Thread.tsx`) with every pane but those the turn's calls named dimmed. Else the takeaway (`desk/<id>/takeaway`): a card at
// the chart card's foot, docked clear of what its facts point at, its facts revealed in turn, each pointing one drawing its
// rings and a connector, and every pane but the lit ones dimmed while it has a spotlight. A running turn that has not posted
// one holds an earlier takeaway back. The card ends with the agent's asks, each pressed sent to its chat (the poster, or the chat its desk was renewed onto).
// A fact marked a note is drawn beside its found anchor instead (`Note.tsx`, placed by `noteAt`), and a fact's bars under it.
// Beside it, the agent's proposal (`Proposal.tsx`), which a working card or the agent's float hides: the takeaway docks clear of
// it, else folds over it to its head and headline until a dock clears it; clear of the float likewise, else folded beside it.
// The card is about its spotlight, its anchors' panes and the panes its turn wrote, and docks over as little of them as it can.
// Where a dock clears those but none clears every anchor too, or each covers over a quarter of a pane it is about, it folds
// in place, its rings and spotlight kept: the trader opens it (its head) to the least covered dock, and folds it again the
// same way. No dock covers a chart's price axis: one that
// would is narrowed to clear it. A dock is seated on the pane under its docked edge (center: its centre), covering it to its
// top, so none of that pane shows past the card, unless the card is about that pane. Docked again whenever the window, the
// canvas, the proposal or the float changes.
// Both live on `body`: a glass ancestor would capture `position: fixed`.
import { settle } from "@taji/kit/shell/motion";
import IconAct from "@taji/kit/ui/IconAct";
import { asOfIn, useNow } from "@taji/kit/state/time";
import { useDisplayTz, useNode, verb } from "@taji/plugin";
import { whenText } from "@taji/plugin/kit/view/figures";
import type { components } from "@taji/wire";
import { X } from "lucide-react";
import { AnimatePresence, motion } from "motion/react";
import { Fragment, type ReactNode, useEffect, useLayoutEffect, useMemo, useReducer, useRef, useState } from "react";
import { createPortal } from "react-dom";
import type { ChatAsk } from "../chats";
import { draftOf, keepDraft } from "../drafts";
import { type Anchor, measure, rowPast, target, useMeasured, watched } from "./anchor";
import { Attention } from "./Attention";
import { Bars, Note } from "./Note";
import { Chip, Rings, ringed, toneStyle, Wire, Words } from "./pointing";
import { ProposalCard, useProposed } from "./Proposal";
import { type Box, type NotePlace, noteAt, overlap } from "./route";
import { Thread, useTurn } from "./Thread";
import { IDLE, type Turn } from "./turn";
import "./takeaway.css";

type Node = components["schemas"]["Takeaway"];
type Sources = components["schemas"]["ToolSources"];
type ChatRef = components["schemas"]["ChatRef"];
export type Dock = "center" | "left" | "right";

/** The card's least width: at 320 px its head, a fact row and its asks wrap to two lines at most (310 puts a fact on three). */
const LEAST = 320;
/** Folded, it holds its head and headline alone: its head wraps to three lines at most down to 220 px. */
const FOLDED_LEAST = 220;

/** The card's box at each dock, first center, left, right, its bottom at `bottom`: center on the canvas's centre, left at `canvas.left + 6`, right ending at `canvas.right - 6`; each seated on the pane of `panes` under its docked edge (center: its centre, and only where the seat meets no strip) at its foot, as wide as it, the docked edge's gutter (center: 6 px) kept on each side, and its top the pane's, where that is between `least` and its own width; each narrowed, its docked edge (center: its centre) kept, until it meets no strip its rows meet, and dropped when that leaves it under `least`. Of those overlapping nothing in `clear` nor over a quarter of any pane of `about`, the first that overlaps no obstacle, else the least overlapped area (ties: the earlier), with its width and a seat's top; null when there is none. */
export function dockOf([w, h]: [w: number, h: number], canvas: { left: number; right: number }, bottom: number, obstacles: Box[], clear: Box[] = [], strips: Box[] = [], least = LEAST, panes: Box[] = [], about: Box[] = []): { dock: Dock; width: number; top?: number } | null {
  const mid = (canvas.left + canvas.right) / 2;
  const span = (dock: Dock): [number, number, number?] | null => {
    let [l, r] = dock === "left" ? [canvas.left + 6, canvas.left + 6 + w] : dock === "right" ? [canvas.right - 6 - w, canvas.right - 6] : [mid - w / 2, mid + w / 2];
    let top: number | undefined;
    const meets = (l: number, r: number, [x, y, sw, sh]: Box) => !(y >= bottom || y + sh <= bottom - h || x >= r || x + sw <= l);
    const edge = dock === "left" ? l : dock === "right" ? r : mid;
    const pane = panes.find(([x, y, pw, ph]) => x <= edge && edge <= x + pw && y < bottom && bottom <= y + ph);
    if (pane) {
      const [x, y, pw] = pane;
      const gutter = dock === "left" ? l - x : dock === "right" ? x + pw - r : 6;
      const [sl, sr] = dock === "left" ? [l, x + pw - gutter] : dock === "right" ? [x + gutter, r] : [x + gutter, x + pw - gutter];
      // A seated center card would be cut about the pane's centre by a strip it meets: it keeps the canvas's centre instead.
      if (sr - sl >= least && sr - sl <= r - l && (dock !== "center" || !strips.some((strip) => meets(sl, sr, strip)))) [l, r, top] = [sl, sr, y];
    }
    const c = (l + r) / 2;
    for (const strip of strips) {
      if (!meets(l, r, strip)) continue;
      const [x, , sw] = strip;
      if (dock === "left") r = x;
      else if (dock === "right") l = x + sw;
      else {
        const half = Math.max(0, Math.min(r - c, x >= c ? x - c : x + sw <= c ? c - x - sw : 0));
        [l, r] = [c - half, c + half];
      }
    }
    return r - l >= least ? [l, r, top] : null;
  };
  const placed = (["center", "left", "right"] as const).flatMap((dock) => {
    const at = span(dock);
    if (!at) return [];
    const y = Math.min(bottom - h, at[2] ?? bottom - h);
    return [{ dock, box: [at[0], y, at[1] - at[0], bottom - y] as Box, top: at[2] }];
  });
  const covered = (box: Box, boxes: Box[]) => boxes.reduce((sum, one) => sum + overlap(box, one), 0);
  const open = placed.filter(({ box }) => !covered(box, clear) && !about.some((pane) => overlap(box, pane) > (pane[2] * pane[3]) / 4));
  if (!open.length) return null;
  const best = open.reduce((best, one) => (covered(one.box, obstacles) < covered(best.box, obstacles) ? one : best));
  return { dock: best.dock, width: best.box[2], ...(best.top !== undefined && { top: best.top }) };
}

/** What a folded takeaway holds, and "open" where the trader can open it: "2 facts · 1 ask · open". Neutral: never "after the proposal". */
export function foldLine(facts: number, asks: number, open: boolean): string {
  const count = (n: number, one: string) => (n ? `${n} ${one}${n > 1 ? "s" : ""}` : "");
  return [count(facts, "fact"), count(asks, "ask"), open ? "open" : ""].filter(Boolean).join(" · ");
}

/** Each shown chart's price axis widened to its pane's edge beyond it, the pane's height: a dock stops at the plot's edge, or beside the chart starts at the pane seam. */
function axesOf(): Box[] {
  return [...document.querySelectorAll(`.fr-center ${PANE} [data-eid="pane.axis"]`)].map((axis) => {
    const [a, pane] = [axis.getBoundingClientRect(), axis.closest(".pane")!.getBoundingClientRect()];
    const right = a.left + a.width / 2 > pane.left + pane.width / 2;
    return right ? [a.left, pane.top, pane.right - a.left, pane.height] : [pane.left, pane.top, a.right - pane.left, pane.height];
  });
}

const boxOf = (el: Element | null): Box[] => {
  const at = el?.getBoundingClientRect();
  return at ? [[at.left, at.top, at.width, at.height]] : [];
};

/** With `spotlight` non-empty: it, then each fact's anchored pane, deduped; else []. */
export function litOf(takeaway: Node): number[] {
  if (!takeaway.spotlight.length) return [];
  return [...new Set([...takeaway.spotlight, ...takeaway.facts.flatMap((fact) => fact.to.map((anchor) => anchor.pane))])];
}

/** By desk, the panes its takeaway's own turn wrote, kept for that takeaway (`at`): the page may drop the turn first. */
const written = new Map<string, { at: number | null; panes: number[] }>();

/** The panes the turn that posted `takeaway` wrote: `turn`'s while it is that turn, else those kept from when it was; [] for a turn the page never followed. */
function useWritten(desk: string, takeaway: Node | null, turn: Turn): number[] {
  const at = takeaway?.at_utc ?? null;
  const own = turn.answered && takeaway?.chat != null && takeaway.chat.session === turn.chat?.session;
  useEffect(() => {
    if (own) written.set(desk, { at, panes: turn.wrote });
  }, [desk, own, at, turn.wrote]);
  const kept = written.get(desk);
  return own ? turn.wrote : kept?.at === at ? kept.panes : [];
}

const PANE = ".pane[data-pane-id]:not([inert])";
const FLOAT = ".agent.float:not([inert],[data-place])";

/** Whether the agent's float shows, rendering again whenever the window, the canvas, the proposal or the float resizes, or
 *  the float shows, hides or moves: what the cards dock against. */
function useFloating(): boolean {
  const [floating, setFloating] = useState(false);
  const [, redraw] = useReducer((n: number) => n + 1, 0);
  const seen = useRef<Element[]>([]);
  // Observers exist only once mounted: a render (and a server render) creates none.
  const watch = useRef<{ told: () => void; sizes: ResizeObserver; shows: MutationObserver } | null>(null);
  useEffect(() => {
    const told = () => {
      setFloating(document.querySelector(FLOAT) !== null);
      redraw();
    };
    const w = { told, sizes: new ResizeObserver(told), shows: new MutationObserver(told) };
    watch.current = w;
    addEventListener("resize", told);
    return () => {
      removeEventListener("resize", told);
      w.sizes.disconnect();
      w.shows.disconnect();
      watch.current = null;
      seen.current = [];
    };
  }, []);
  // Re-aimed when what it watches mounts, goes or is replaced.
  useEffect(() => {
    const w = watch.current;
    if (!w) return;
    const now = [...document.querySelectorAll(".fr-center, .ta-proposal, .agent.float")];
    if (now.length === seen.current.length && now.every((el, i) => el === seen.current[i])) return;
    seen.current = now;
    w.sizes.disconnect();
    w.shows.disconnect();
    for (const el of now) w.sizes.observe(el);
    for (const el of now.filter((one) => one.matches(".agent.float"))) w.shows.observe(el, { attributes: true, attributeFilter: ["inert", "data-place", "style"] });
    w.told();
  });
  return floating;
}

/** For panes non-empty, on a grid that shows one of them, every pane not lit dimmed and each lit one edged in `--glass-shadow`, as a sheet adopted while mounted: the page's CSP (`style-src 'self'`) refuses a rendered `<style>`. Nothing for []. */
export function Spotlight({ panes }: { panes: number[] }) {
  const lit = panes.map((id) => `[data-pane-id="${id}"]`).join(",");
  useEffect(() => {
    if (!lit) return;
    const sheet = new CSSStyleSheet();
    // Scoped to a grid holding a lit pane: a takeaway held over another layout dims nothing.
    const grid = `.fr-center .grid:has(${PANE}:is(${lit}))`;
    sheet.replaceSync(`${grid} ${PANE}:not(${lit}){filter:brightness(.82) saturate(.92)}${grid} ${PANE}:is(${lit}){--pane-edge:var(--glass-shadow)}`);
    document.adoptedStyleSheets = [...document.adoptedStyleSheets, sheet];
    return () => void (document.adoptedStyleSheets = document.adoptedStyleSheets.filter((one) => one !== sheet));
  }, [lit]);
  return null;
}

/** `text` to `chat` as the user's message (`when: "next"`), true on a 200; else, or with no chat, put before the desk's
 *  draft, `show()` called, false. */
export async function askNext(desk: string, chat: ChatRef | null, text: string, show: () => void): Promise<boolean> {
  if (chat && (await verb("agent/prompt", { session: chat.session, text, when: "next" })).status === 200) return true;
  const now = draftOf(desk).text;
  keepDraft(desk, { text: now ? `${text}\n${now}` : text });
  show();
  return false;
}

/** A level's glow: along its line from its pane's left edge to its box. */
const glowOf = (at: Box, pane: Box): Box => [pane[0], at[1] + at[3] / 2 - 6, at[0] - pane[0], 12];

/** What lands in the card, grown from no height so the card's own height animates; clipped only while it grows, and `clip`
 *  sets up no formatting context, so margins collapse as they will once it is done. */
const SHUT = { height: 0, overflow: "clip" };
const GROWN = { height: "auto", transitionEnd: { overflow: "visible" } };
function Grow({ still, children }: { still: boolean; children: ReactNode }) {
  return (
    <motion.div initial={still ? false : SHUT} animate={GROWN} transition={settle}>
      {children}
    </motion.div>
  );
}

/** When the takeaway was posted, the time its figures are from. */
function When({ at }: { at: number }) {
  const zone = useDisplayTz();
  const now = useNow(30_000);
  return (
    <time className="ta-when" dateTime={new Date(at * 1000).toISOString()} data-tip={asOfIn(zone)(at)}>
      {whenText(at, zone, now / 1000)}
    </time>
  );
}

function Card({ takeaway, wrote, onAsk }: { takeaway: Node; wrote: number[]; onAsk: (text: string) => Promise<boolean> }) {
  const section = useRef<HTMLElement>(null);
  const chips = useRef<(HTMLElement | null)[]>([]).current;
  const notes = useRef<(HTMLElement | null)[]>([]).current;
  const [still] = useState(() => matchMedia("(prefers-reduced-motion: reduce)").matches);
  const [pressed, setPressed] = useState(false);
  // Steps revealed: fact i at 0.6 + i s, then the aside and next as one more step. The card is keyed on its `at_utc`,
  // so a new takeaway starts over.
  const steps = takeaway.facts.length + 1;
  const [step, setStep] = useState(still ? steps : 0);
  // biome-ignore lint/correctness/useExhaustiveDependencies: scheduled once, on arrival
  useEffect(() => {
    if (still) return;
    const timers = Array.from({ length: steps }, (_, i) => setTimeout(() => setStep(i + 1), (0.6 + i) * 1000));
    return () => timers.forEach(clearTimeout);
  }, []);
  // Folded over the agent's proposal, or beside the agent's float, where no dock clears it at the card's last unfolded size:
  // the folded card's smaller box would clear one. Folded in place ("anchor") where a dock clears those but none clears every
  // anchor too, or each covers over a quarter of a pane the card is about, until the trader opens it.
  const [cleared, setCleared] = useState<"proposal" | "float" | "anchor" | null>(null);
  const [opened, setOpened] = useState(false);
  const folded = cleared === "anchor" && opened ? null : cleared;
  // Folded in place where no folded dock clears: standing on the proposal, where the fold over it stands, if that clears.
  const [onProposal, setOnProposal] = useState(false);
  const over = folded === "proposal" || (folded === "anchor" && onProposal);
  const full = useRef<[w: number, h: number]>([0, 0]);
  // A growing row moves the rows above it: their connectors follow the card's size.
  const [, redraw] = useReducer((n: number) => n + 1, 0);
  useEffect(() => {
    const sizes = new ResizeObserver(redraw);
    if (section.current) sizes.observe(section.current);
    return () => sizes.disconnect();
  }, []);
  const shown = folded ? 0 : Math.min(step, takeaway.facts.length);
  // Folded in place it still points: each revealed fact's rings.
  const pointed = folded === "anchor" ? Math.min(step, takeaway.facts.length) : shown;
  const tail = step === steps && !folded;

  const anchors = takeaway.facts.flatMap((fact) => fact.to);
  const about = [...new Set([...takeaway.spotlight, ...anchors.map((anchor) => anchor.pane), ...wrote])];
  const boxes = useMeasured<Anchor>([...anchors, ...[...anchors.map((anchor) => anchor.pane), ...about].map((pane) => ({ pane, price: null }))], target, measure, watched);
  const rings = boxes.slice(0, anchors.length);
  const glows = anchors.map((anchor, i) => (anchor.price == null ? null : boxes[anchors.length + i]!));
  const obstacles = [...rings.flatMap((at) => (at ? [ringed(at)] : [])), ...rings.flatMap((at, i) => (at && glows[i] ? [glowOf(at, glows[i])] : []))];
  // The panes the card is about, whole: docked off, never routed round.
  const subjects = boxes.slice(anchors.length * 2).flatMap((at) => (at ? [at] : []));
  // Each fact's slice of the anchors, whether it is drawn as a note (its anchor found), and the last revealed row that
  // points: an earlier connector fades once it shows.
  let from = 0;
  const each = takeaway.facts.map((fact) => ({ fact, from, note: fact.note && rings[from] != null, to: (from += fact.to.length) }));
  const latest = each.findLastIndex(({ fact, note }, i) => i < shown && !note && fact.to.length > 0);

  // `rise`, a seated card's height up to its pane's top (`dockOf`); `shift`, a seated center card's centre past the canvas's.
  const [dock, setDock] = useState<{ dock: Dock; width: number | null; rise: number | null; shift: number }>({ dock: "center", width: null, rise: null, shift: 0 });
  const [places, setPlaces] = useState<(NotePlace | null)[]>([]);
  useLayoutEffect(() => {
    const el = section.current;
    const canvas = document.querySelector(".fr-center")?.getBoundingClientRect();
    if (!el || !canvas) return;
    const card = el.getBoundingClientRect();
    const proposal = boxOf(document.querySelector(".ta-proposal"));
    const float = boxOf(document.querySelector(FLOAT));
    if (!folded) full.current = [el.style.width ? full.current[0] : card.width, card.height];
    // Folded over the proposal, the card stands on it, whose foot is the docks'.
    const bottom = over && proposal[0] ? proposal[0][1] + proposal[0][3] : card.bottom;
    const axes = axesOf();
    const fit = (at: { dock: Dock; width: number; top?: number }) => {
      const mid = (canvas.left + canvas.right) / 2;
      const seat = at.dock === "center" && at.top !== undefined ? panes.find(([x, y, pw]) => y === at.top && x <= mid && mid <= x + pw) : undefined;
      const shift = seat ? seat[0] + seat[2] / 2 - mid : 0;
      const now = { dock: at.dock, width: at.width < full.current[0] ? at.width : null, rise: at.top === undefined ? null : bottom - at.top, shift };
      setDock((was) => (was.dock === now.dock && was.width === now.width && was.rise === now.rise && was.shift === now.shift ? was : now));
    };
    // No dock is seated on a pane the card is about: opened over it, the card covers as little of it as it can.
    const unseated = subjects.map((at) => at.join());
    const panes = [...document.querySelectorAll(`.fr-center ${PANE}`)].flatMap(boxOf).filter((pane) => !unseated.includes(pane.map(Math.round).join()));
    const clear = [...proposal, ...float];
    const pointsAt = rings.flatMap((at) => (at ? [ringed(at)] : []));
    const soft = [...obstacles, ...subjects];
    // With nothing to clear and no dock wide enough beside the axes, the least covered at its full width, seated nowhere: a seat
    // narrower than `LEAST` wraps the card taller, into the axes it was meant to skip.
    const clearing = (also: Box[], about: Box[]) =>
      dockOf(full.current, canvas, bottom, soft, [...clear, ...also], axes, LEAST, panes, about) ?? (clear.length ? null : dockOf(full.current, canvas, bottom, soft, also, [], 0, [], about));
    const clean = clearing(pointsAt, subjects);
    const docked = clean ?? clearing([], []);
    const anchor = !clean && docked !== null;
    if (anchor && !opened) {
      // Folded where its folded box clears the proposal, the float and every anchor: at a dock, else on the proposal, else at the least covered dock.
      const h = folded ? card.height : full.current[1];
      const small = dockOf([full.current[0], h], canvas, bottom, soft, [...clear, ...pointsAt], axes, FOLDED_LEAST, panes);
      const stand = proposal[0] && ([proposal[0][0], proposal[0][1] - 8 - h, proposal[0][2], h] as Box);
      const standing = !small && !!stand && ![...float, ...pointsAt].some((box) => overlap(stand, box) > 0);
      setOnProposal(standing);
      fit(small ?? docked);
    } else if (docked) fit(docked);
    else if (!proposal.length) {
      // Beside the float, 8 px off it, narrowed down to the folded card's least.
      const beside = dockOf([full.current[0], folded ? card.height : full.current[1]], canvas, card.bottom, [...soft, ...float], [], [...axes, ...float.map(([x, y, w, h]): Box => [x - 8, y, w + 16, h])], FOLDED_LEAST);
      if (beside) fit(beside);
    }
    setCleared(anchor ? "anchor" : docked ? null : proposal.length ? "proposal" : "float");
    const placed: Box[] = [[card.left, card.top, card.width, card.height]];
    const next = each.map(({ fact, from, note }, i) => {
      const at = notes[i];
      if (!note || i >= shown || !at) return null;
      const size: [number, number] = [at.offsetWidth, at.offsetHeight];
      const place = noteAt(size, ringed(rings[from]!), fact.to[0]!.price != null, [canvas.left, canvas.top, canvas.width, canvas.height], [...obstacles, ...placed]);
      placed.push([place.left, place.top, ...size]);
      return place;
    });
    if (JSON.stringify(next) !== JSON.stringify(places)) setPlaces(next);
  });

  const dismiss = () => void verb("ui/takeaway", { desk: takeaway.desk, at_utc: takeaway.at_utc });
  const who = (
    <>
      {takeaway.chat?.name ?? "Agent"}
      {takeaway.at_utc !== null && <When at={takeaway.at_utc} />}
    </>
  );
  return (
    <>
      <section
        ref={section}
        className="ta"
        data-eid="agent.takeaway"
        data-dock={over ? undefined : dock.dock}
        data-over={over ? "proposal" : undefined}
        data-folded={folded ?? undefined}
        style={over ? undefined : { ...(dock.width && { width: dock.width }), ...(dock.rise && !folded && { minHeight: dock.rise }), ...(dock.shift && { translate: `calc(-50% + ${dock.shift}px) 0` }) }}
        aria-label="Agent's takeaway"
        onKeyDown={(event) => {
          if (event.key === "Escape") dismiss();
        }}
      >
        <div className="ta-head">
          {cleared === "anchor" ? (
            <button type="button" className="ta-who ta-toggle" data-eid="agent.takeaway.open" aria-expanded={opened} onClick={() => setOpened((was) => !was)}>
              {who}
            </button>
          ) : (
            <span className="ta-who">{who}</span>
          )}
          {takeaway.tally && <span className="ta-tally">{takeaway.tally}</span>}
          <IconAct className="ta-dismiss" label="Dismiss" eid="agent.takeaway.dismiss" icon={X} onClick={dismiss} />
        </div>
        <p className="ta-headline" aria-live="polite">
          <Words text={takeaway.headline!} />
        </p>
        {folded && (takeaway.facts.length > 0 || takeaway.asks.length > 0) && (
          <p className="ta-next">
            <span className="ta-arrow">→</span> {foldLine(takeaway.facts.length, takeaway.asks.length, folded === "anchor")}
          </p>
        )}
        {each.slice(0, shown).map(
          ({ fact, note }, i) =>
            !note && (
              <Grow key={i} still={still}>
                <motion.div className="ta-fact" initial={{ opacity: 0, y: 6 }} animate={{ opacity: 1, y: 0 }} transition={settle}>
                  {fact.to.length ? <Chip label={fact.label} tone={fact.tone} onRef={(el) => void (chips[i] = el)} /> : <span className="ta-label">{fact.label}</span>}
                  <span>
                    <Words text={fact.value} strong />
                  </span>
                  {fact.bars.length > 0 && <Bars bars={fact.bars} />}
                </motion.div>
              </Grow>
            ),
        )}
        {tail && (takeaway.aside || takeaway.next || takeaway.asks.length > 0) && (
          <Grow still={still}>
            {takeaway.aside && (
              <p className="ta-aside">
                Set aside:{" "}
                {takeaway.aside.items.map((item) => (
                  <s key={item}>{item}</s>
                ))}{" "}
                · {takeaway.aside.why}
              </p>
            )}
            {takeaway.next && (
              <p className="ta-next">
                <span className="ta-arrow">→</span> {takeaway.next}
              </p>
            )}
            {takeaway.asks.length > 0 && (
              <ul className="ta-asks" aria-label="Ask next">
                {takeaway.asks.map((ask) => (
                  <li key={ask}>
                    <button
                      type="button"
                      data-eid="agent.takeaway.ask"
                      disabled={pressed}
                      onClick={async () => {
                        setPressed(true);
                        if (!(await onAsk(ask))) setPressed(false);
                      }}
                    >
                      {ask}
                    </button>
                  </li>
                ))}
              </ul>
            )}
          </Grow>
        )}
      </section>
      {each.slice(0, shown).map(({ fact, note }, i) => note && <Note key={i} fact={fact} place={places[i] ?? null} onRef={(el) => void (notes[i] = el)} />)}
      {each.slice(0, pointed).map(({ fact, from, to, note }, i) => {
        const ring = rings[from];
        return (
          fact.to.length > 0 && (
            <Fragment key={i}>
              <Rings tone={fact.tone} boxes={rings.slice(from, to)} glows={glows.slice(from, to)} eid="agent.takeaway.ring" />
              {fact.to.map((anchor, k) => {
                const at = rings[from + k];
                const past = at && rowPast(anchor);
                return (
                  past && (
                    <div key={k} className="pt-past" aria-hidden="true" style={{ ...toneStyle(fact.tone), left: at[0], top: at[1], width: at[2], height: at[3] }}>
                      {past === "up" ? "↑" : "↓"} {anchor.row}
                    </div>
                  )
                );
              })}
              {ring && !note && !folded && (
                <Wire
                  tone={fact.tone}
                  row={() => chips[i]?.closest<HTMLElement>(".ta-fact") ?? undefined}
                  ring={ringed(ring)}
                  avoid={obstacles.filter((box) => box.join() !== ringed(ring).join())}
                  layer={section}
                  done={i < latest}
                  eid="agent.takeaway.wire"
                />
              )}
            </Fragment>
          )
        );
      })}
      <Spotlight panes={folded && folded !== "anchor" ? [] : litOf(takeaway)} />
    </>
  );
}

export default function Takeaway({
  deskId,
  turn = IDLE,
  conversation = false,
  onShow,
  onOpen,
}: {
  deskId: string;
  turn?: Turn;
  conversation?: boolean;
  onShow: () => void;
  onOpen: () => void;
}) {
  const takeaway = useNode<Node>(`desk/${deskId}/takeaway`).data;
  const sourced = useNode<Sources>("ui/sources").data;
  const sources = turn.sourced && sourced?.desk === deskId && turn.chat !== null && sourced.chat?.session === turn.chat.session ? sourced.items : [];
  const { proposed, forget } = useProposed();
  const floating = useFloating();
  const held = takeaway && takeaway.headline !== null && !(turn.live && !turn.answered) ? takeaway : null;
  const wrote = useWritten(deskId, takeaway ?? null, turn);
  const working = turn.live && !conversation && !held && turn.row !== null;
  const proposal = working || floating ? null : proposed;
  // A recount's card lights its takeaway's panes until the turn names one of its own.
  const recount = takeaway?.headline != null && !turn.lit.length && turn.ask !== null && takeaway.asks.includes(turn.ask) && takeaway.chat?.session === turn.chat?.session;
  return createPortal(
    <>
      <AnimatePresence>{working && <Thread key="thread" turn={turn} sources={sources} onOpen={onOpen} />}</AnimatePresence>
      {proposal && <ProposalCard key={proposal.account} proposed={proposal} onForget={forget} />}
      {held && <Card key={held.at_utc} takeaway={held} wrote={wrote} onAsk={(text) => askNext(deskId, held.chat, text, onShow)} />}
      {working && <Attention at={turn.at} />}
      {working && <Spotlight panes={recount ? litOf(takeaway) : turn.lit} />}
    </>,
    document.body,
  );
}

/** The shown desk's agent surface: the takeaway and the working card, from the desk's chat, and the book account's agent proposal. */
export function Island({ deskId, conversation, onChat, onShow }: { deskId: string; conversation: boolean; onChat: (ask: ChatAsk) => void; onShow: () => void }) {
  const turn = useTurn(deskId);
  // The turn is read again each frame of the chat: the island is drawn again only once it moves.
  return useMemo(
    () => <Takeaway deskId={deskId} turn={turn} conversation={conversation} onShow={onShow} onOpen={() => void (turn.chat && onChat({ desk: deskId, ...turn.chat }))} />,
    [deskId, turn, conversation, onChat, onShow],
  );
}
