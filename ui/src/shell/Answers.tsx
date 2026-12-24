// The answers an agent's reply opened (the layout read's `answers`), in no layout until kept. On the window the shown one
// (the kernel's `shown`, the one focused last) floats over the desk on the popup's glass, its head a written plugin's mark (C1, as a pane head's), the title, a stored table's badge and the hosts each written plugin it folds reaches, or the written plugin it shows, under the strip of chips in the
// order they opened, so a chip never moves, from the frame's left edge and clear of a chart's price axis; a chip recalls its answer (`focus_pane`). Collapsing is the window's alone:
// Escape and the shown chip hide the frame and post nothing, so a passing look costs nothing, and an answer an installed or written
// plugin draws stays mounted, inert, while hidden, so it comes back as it was (`installed.tsx` `KEPT_MAX`); Ask mentions it, as a pane head does; Dismiss ends the answer,
// Keep docks it. A view its agent is still writing (`agent/drawing.ts`) floats there over any answer, its chip last, its
// controls working, what acts past it inert (`View.tsx` `onParam`) and its head without Ask, Keep and Dismiss; its answer then takes its place in the same elements. A faulted answer over a written product draws the kept pane's fault view (`Fault.tsx`), a framed one's frame its own (`FrameFault`). The rectangle is
// this component's, gone with a reload. On the phone the chips follow the pane strip's (`Phone.tsx`) and an answer opens
// in a sheet carrying Keep and Dismiss.
import { Minus, X } from "lucide-react";
import { useReducedMotion } from "motion/react";
import { memo, useLayoutEffect, useMemo, useRef, useState, useSyncExternalStore, type CSSProperties, type KeyboardEvent, type PointerEvent as ReactPointerEvent } from "react";
import { sayRefused, usePaneShown } from "@taji/plugin";
import { panes, PaneShown, useRegistry } from "@taji/plugin/host";
import { tipKeys } from "@taji/kit/shell/keymap";
import type { Answer, LayoutNode } from "@taji/kit/shell/layout";
import Act from "@taji/kit/ui/Act";
import Badge from "@taji/kit/ui/Badge";
import Corner, { type Size } from "@taji/kit/ui/Corner";
import { grabbed } from "@taji/kit/ui/drag";
import Float, { grow } from "@taji/kit/ui/Float";
import IconAct from "@taji/kit/ui/IconAct";
import PhoneSheet, { type Height } from "@taji/kit/ui/Sheet";
import { callOf, setDrawn, useDrawing } from "../agent/drawing";
import { publishAnswerEdge } from "../agent/place";
import { Reloadable } from "../failed";
import Fault, { storedTable, tabled, useTabled } from "./Fault";
import PaneState, { hidesBody, pinOf, Sourced } from "./PaneState";
import NotBuilt from "./NotBuilt";
import { AskPane, Reach, TradesMark, WrittenMark } from "./PaneHead";
import { installedName, writtenBy } from "./installed";
import { useRead } from "./useRead";
import { boxPx, closePaneAct, focusPane, followedChartOf, intoView, keepAnswer, moveBox, popupBox, refusedLine, wordOf, type Box } from "./layout";
import "./answers.css";

/** The frame's first width, at which two columns each take a figure at full size (`view.css`'s 240px); its height, a view's the most it takes, is as much of the canvas as `popupBox` gives a popup. */
const FIRST: Size = { w: 528, h: Infinity };
/** Its first inset from the right edge it opens against: a chart's price axis (`--axis-price`, 60px) and 8px. */
const INSET = 68;
/** The least a corner leaves the strip and the frame under it. */
const LEAST: Size = { w: 280, h: 200 };

const wordFor = (answer: Answer) => answer.title ?? wordOf(answer.kind);
const told = (post: Promise<string | null>) => void post.then((line) => line && sayRefused(line));
const keep = (deskId: string, paneId: number) => told(keepAnswer(deskId, paneId));
const dismiss = (deskId: string, paneId: number) => told(closePaneAct(deskId, paneId).then(refusedLine));

/** The shown answer's frame on screen; null while it is collapsed, under a drawing or there is none. */
export const openAnswer = () => document.querySelector<HTMLElement>('[data-eid="answer"]');

/** The answers open on screen, as `<desk>/<pane>`: the conversation's card draws a view only where its answer does not already. */
const opened = new Set<string>();
const heard = new Set<() => void>();
const wake = () => heard.forEach((hear) => hear());
const listen = (hear: () => void) => (heard.add(hear), () => void heard.delete(hear));
export const useAnswerOpen = (deskId: string, paneId: number | undefined) => useSyncExternalStore(listen, () => opened.has(`${deskId}/${paneId}`));
function useOpened(key: string | null) {
  useLayoutEffect(() => {
    if (key === null) return;
    opened.add(key);
    wake();
    return () => {
      opened.delete(key);
      wake();
    };
  }, [key]);
}

/** The answer as `Fault` and `AskPane` take a pane. */
const paneOf = (answer: Answer) => ({ paneId: answer.pane_id, kind: answer.kind, props: answer.props, title: answer.title, origin: answer.origin, state: answer.state, sentence: answer.sentence, unread: answer.unread });

/** The answer's pane body, as the canvas draws a pane's: its condition's line (`PaneState`), a fault's view, or with Show as
 *  table its stored rows. The shown answer's frame is open here, so its keys act on it: each act names its key. Memoised:
 *  a drawing's growth renders no other answer. */
const Body = memo(function Body({ deskId, node, answer, shown, writing = false }: { deskId: string; node: LayoutNode; answer: Answer; shown: boolean; writing?: boolean }) {
  useTabled();
  useRegistry();
  const pane = paneOf(answer);
  const fault = answer.state === "fault";
  const stored = fault && tabled(deskId, answer.pane_id) ? storedTable(pane) : null;
  const kind = stored ? "taji.table" : answer.kind;
  const one = panes().find((pane) => pane.kind === kind);
  const chart = followedChartOf(node, answer.pane_id);
  if (fault && !stored)
    return (
      <div className="pane-body">
        <Fault deskId={deskId} pane={pane} word={wordFor(answer)} here />
      </div>
    );
  return (
    <>
      <PaneState deskId={deskId} pane={pane} kind={kind} bare={false} stored={!!stored} here />
      {!hidesBody(pane, kind, false) && (
        <Sourced deskId={deskId} paneId={answer.pane_id} source={one?.source} provider={pinOf(answer)}>
          <div className="pane-body" data-writing={writing || undefined}>
            {!one ? (
              <NotBuilt kind={kind} />
            ) : (
              <PaneShown value={shown}>
                <Reloadable key={kind}>
                  <one.Body
                    deskId={deskId}
                    chart={chart === null ? null : `desk/${deskId}/chart/${chart}`}
                    linked={false}
                    place={`${deskId}/${answer.pane_id}`}
                    paneId={answer.pane_id}
                    props={stored ?? answer.props}
                    active={false}
                    maximized={false}
                    onMaximize={null}
                    onParam={writing ? (name, value) => setDrawn(deskId, name, value) : undefined}
                  />
                </Reloadable>
              </PaneShown>
            )}
          </div>
        </Sourced>
      )}
    </>
  );
});

/** The strip's chip of the answer in front. */
const frontChip = (strip: HTMLElement | null) => strip?.querySelector<HTMLElement>('[aria-current="true"]') ?? null;

/** Whether a frame draws the answer, which it keeps while hidden. */
const framed = ({ kind, state }: Answer) => state !== "fault" && (installedName(kind) !== null || writtenBy(kind) !== null);

/** The window's answers over a `canvas`-sized canvas, opening against `right` (`chartEdge`, in px): the strip, and the shown answer's frame unless collapsed; a drawing as
 *  the last of them, in no layout and under no pane id yet (0). */
export default function Answers({ deskId, node, canvas, right }: { deskId: string; node: LayoutNode; canvas: Size; right: number }) {
  const { drawing, landed } = useDrawing(deskId, node.answers);
  const pending = useMemo(
    (): Answer | null => drawing && { pane_id: 0, kind: "taji.view", props: drawing.props, title: drawing.title, chat: null, at_utc: 0, last_focus_utc: 0, lease: null, badge: null, origin: null, state: null, sentence: null },
    [drawing],
  );
  const answers = [...(node.answers ?? [])].sort((a, b) => a.at_utc - b.at_utc);
  // One key from a call's first part to its answer, so what is drawn stays mounted as it lands.
  const keyOf = (answer: Answer) => (answer === pending ? drawing!.call : ((landed?.paneId === answer.pane_id ? landed.call : callOf(deskId, answer.pane_id)) ?? String(answer.pane_id)));
  const focusOf = (answer: Answer) => `${answer.pane_id}@${answer.last_focus_utc}`;
  const shown = answers.find((one) => one.pane_id === node.shown) ?? null;
  // The focus collapsed: a newly shown answer opens, and one focused again (the conversation's Pop out).
  const [collapsed, setCollapsed] = useState<string | null>(null);
  // The drawing collapsed, or left for another answer; its answer lands as collapsed as it was.
  const [left, setLeft] = useState<{ call: string; to: "chip" | "answer" } | null>(null);
  const arrived = left && answers.find((one) => keyOf(one) === left.call);
  if (arrived) {
    setLeft(null);
    if (left.to === "chip") setCollapsed(focusOf(arrived));
  }
  const away = pending !== null && left?.call === drawing!.call ? left.to : null;
  const front = pending && away !== "answer" ? pending : shown;
  const [rect, setRect] = useState<Box | null>(null);
  // Its corner gave the rectangle its height: until then a view's frame takes its parts' (answers.css).
  const [sized, setSized] = useState(false);
  const open = front !== null && (front === pending ? away === null : collapsed !== focusOf(front));
  const onScreen = usePaneShown();
  const still = useReducedMotion() ?? false;
  const root = useRef<HTMLDivElement>(null);
  const strip = useRef<HTMLElement>(null);
  const frame = useRef<HTMLElement>(null);
  const glass = useRef<HTMLDivElement>(null);
  // The frame opens out of its chip, its pane and its glass as one, as the popup opens out of its dock app.
  const from = open ? keyOf(front) : null;
  // Its last button is Collapse while it is written and Dismiss once it lands.
  const { onClickCapture } = useRead(`${from} ${front === pending}`);
  useOpened(open && front !== pending && canvas.w > 0 ? `${deskId}/${front.pane_id}` : null);
  useLayoutEffect(() => {
    if (from === null) return;
    const moving = grow([frame.current, glass.current], frontChip(strip.current), still);
    return () => moving.forEach((one) => one.complete());
  }, [from, still]);
  // Where the frame opens, not where it is dragged: the conversation stands clear of the first and never chases the second.
  const inset = canvas.w - right + INSET;
  const first = popupBox(null, FIRST, canvas, LEAST, inset);
  const edge = open && canvas.w > 0 ? first.x : null;
  useLayoutEffect(() => {
    if (edge === null) return;
    publishAnswerEdge(root.current!.parentElement!.getBoundingClientRect().left + edge);
    return () => publishAnswerEdge(null);
  }, [edge]);
  const all = pending ? [...answers, pending] : answers;
  if (all.length === 0 || canvas.w === 0) return null;

  const held = popupBox(rect, FIRST, canvas, LEAST, inset);
  // Until then the most height it takes, no lower than leaves room for it: one moved lower is let down inside (`--ans-down`).
  const at = sized ? held : { ...held, y: Math.min(held.y, canvas.h - first.h), h: first.h };
  /** The strip and the frame as drawn, which a view's parts leave shorter than the rectangle. */
  const seen = (): Box => {
    const [top, room] = [strip.current!.offsetTop, frame.current!.parentElement!];
    return { x: at.x, y: at.y + top, w: at.w, h: room.offsetTop + room.offsetHeight - top };
  };
  const resize = (size: Size | null) => {
    setRect(size && { ...seen(), ...size });
    setSized(size !== null);
  };
  const collapse = (focusChip: boolean) => {
    if (!front) return;
    if (front === pending) setLeft({ call: drawing!.call, to: "chip" });
    else setCollapsed(focusOf(front));
    if (focusChip) frontChip(strip.current)?.focus();
  };
  const onChip = (answer: Answer) => {
    if (answer === front) return open ? collapse(false) : answer === pending ? setLeft(null) : setCollapsed(null);
    if (answer === pending) return setLeft(null);
    if (pending) {
      setLeft({ call: drawing!.call, to: "answer" });
      setCollapsed(null);
    }
    if (answer !== shown) void focusPane(deskId, answer.pane_id);
  };
  // After any menu open in the frame: a menu is portalled, so its Escape reaches here from outside and is its own.
  const onKey = (event: KeyboardEvent<HTMLDivElement>) => {
    if (event.key !== "Escape" || event.defaultPrevented || !open || !event.currentTarget.contains(event.target as Element)) return;
    event.preventDefault();
    collapse(true);
  };
  const press = (start: ReactPointerEvent<HTMLDivElement>) => {
    if (start.button === 0 && grabbed(start.target as Element)) moveBox(start, seen(), canvas, setRect, () => {});
  };
  const drawn = all.filter((answer) => (open && answer === front) || framed(answer));

  return (
    <div ref={root} className="ans" data-eid="answers" data-sized={sized || undefined} style={{ ...boxPx(at), "--ans-down": `${held.y - at.y}px` } as CSSProperties} onKeyDown={onKey}>
      <nav className="ans-strip" aria-label="Answers" ref={strip}>
        {all.map((answer) => {
          const current = answer === front;
          return (
            <button
              key={keyOf(answer)}
              type="button"
              className="ans-chip"
              data-eid={`answers.chip.${answer === pending ? "drawing" : answer.pane_id}`}
              data-answer={answer === pending ? undefined : answer.pane_id}
              aria-current={current}
              aria-expanded={current ? open : undefined}
              aria-controls={current && open ? `${deskId}-answer` : undefined}
              data-tip={current ? (open ? `Collapse ${wordFor(answer)}` : `Show ${wordFor(answer)}`) : wordFor(answer)}
              onClick={() => onChip(answer)}
            >
              {wordFor(answer)}
            </button>
          );
        })}
      </nav>
      {drawn.length > 0 && (
        <div className="ans-room" inert={!open}>
          {open && <Float ref={glass} className="ans-glass" corner="--r-glass-dialog" aria-hidden />}
          {drawn.map((answer) => {
            if (!open || answer !== front)
              return (
                <section key={keyOf(answer)} className="pane ans-frame" inert>
                  {/* In the head's place, so the body keeps its own and is not mounted again. */}
                  {null}
                  <Body deskId={deskId} node={node} answer={answer} shown={false} />
                </section>
              );
            const word = wordFor(answer);
            const writing = answer === pending;
            return (
              // A drawing is no answer yet: the window's keys (`openAnswer`) and a picture of pane 0 find none.
              <section key={keyOf(answer)} className="pane ans-frame" ref={frame} id={`${deskId}-answer`} data-eid={writing ? "answer.drawing" : "answer"} data-pane-id={writing ? undefined : answer.pane_id} data-kind={answer.kind} aria-label={word}>
                <div className="pane-head" data-drag="" onPointerDown={press} onClickCapture={onClickCapture}>
                  <WrittenMark kind={answer.kind} />
                  <TradesMark kind={answer.kind} />
                  <span className="ph-kind" data-eid="answer.title">
                    {word}
                  </span>
                  {writing ? <span className="badge">Drawing</span> : <Badge badge={answer.badge} />}
                  {!writing && <Reach deskId={deskId} kind={answer.kind} props={answer.props} origin={answer.origin} here />}
                  <span className="ans-gap" />
                  {!writing && <AskPane deskId={deskId} pane={paneOf(answer)} word={word} here onSaid={sayRefused} />}
                  <IconAct label="Collapse" eid="answer.collapse" icon={Minus} onClick={() => collapse(true)} />
                  {!writing && (
                    <>
                      <Act eid="answer.keep" data-tip="Dock it in this layout" {...tipKeys("keep")} onClick={() => keep(deskId, answer.pane_id)}>
                        Keep
                      </Act>
                      <IconAct label="Dismiss" eid="answer.dismiss" icon={X} onClick={() => dismiss(deskId, answer.pane_id)} />
                    </>
                  )}
                </div>
                <Body deskId={deskId} node={node} answer={answer} shown={onScreen} writing={writing} />
                <Corner
                  eid="answer.resize"
                  name={`Resize ${word}`}
                  size={seen}
                  least={LEAST}
                  room={() => ({ w: canvas.w - at.x, h: canvas.h - seen().y })}
                  onLive={(size) => size && resize(size)}
                  onCommit={resize}
                />
              </section>
            );
          })}
        </div>
      )}
    </div>
  );
}

/** The phone's answers: a chip each after the pane strip's, in the order they opened; a tap recalls the answer in a sheet. */
export function PhoneAnswers({ deskId, node }: { deskId: string; node: LayoutNode }) {
  const answers = [...(node.answers ?? [])].sort((a, b) => a.at_utc - b.at_utc);
  const [sheet, setSheet] = useState<number | null>(null);
  const [height, setHeight] = useState<Height>("half");
  const open = answers.find((one) => one.pane_id === sheet) ?? null;
  if (answers.length === 0) return null;
  const tap = (answer: Answer) => {
    setSheet(answer.pane_id);
    void focusPane(deskId, answer.pane_id);
  };
  const then = (act: (deskId: string, paneId: number) => void) => () => {
    if (!open) return;
    setSheet(null);
    act(deskId, open.pane_id);
  };
  return (
    <>
      <i className="ans-sep" aria-hidden="true" />
      {answers.map((answer) => {
        const Icon = panes().find((pane) => pane.kind === answer.kind)?.Icon;
        return (
          <button
            key={answer.pane_id}
            type="button"
            className="ans-ph"
            data-eid={`ph.answer.${answer.pane_id}`}
            // A newly shown answer comes into the strip's view, so one the agent just opened is seen.
            ref={answer.pane_id === node.shown ? intoView : undefined}
            onClick={() => tap(answer)}
          >
            {Icon && <Icon />}
            {wordFor(answer)}
          </button>
        );
      })}
      <PhoneSheet open={open !== null} height={height} onHeight={setHeight} onClose={() => setSheet(null)} title={<span className="ans-title">{open ? wordFor(open) : ""}</span>}>
        {open && (
          <div className="ans-sheet" data-eid="ph.answer">
            <Body deskId={deskId} node={node} answer={open} shown />
            <div className="ans-sheet-acts">
              <Act eid="ph.answer.dismiss" onClick={then(dismiss)}>
                Dismiss
              </Act>
              <Act eid="ph.answer.keep" variant="safe" onClick={then(keep)}>
                Keep
              </Act>
            </div>
          </div>
        )}
      </PhoneSheet>
    </>
  );
}
