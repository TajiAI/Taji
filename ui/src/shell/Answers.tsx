// The answers an agent's reply opened (the layout read's `answers`), in no layout until kept. On the window the shown one
// (the kernel's `shown`, the one focused last) floats over the desk on the popup's glass, its head a written plugin's mark (C1, as a pane head's), the title, a stored table's badge and the hosts each written plugin it folds reaches, or the written plugin it shows, under the strip of chips in the
// order they opened, so a chip never moves, from the frame's left edge and clear of a chart's price axis; a chip recalls its answer (`focus_pane`). Collapsing is the window's alone:
// Escape and the shown chip hide the frame and post nothing, so a passing look costs nothing, and an answer an installed or written
// plugin draws stays mounted, inert, while hidden, so it comes back as it was (`installed.tsx` `KEPT_MAX`); Ask mentions it, as a pane head does; Dismiss ends the answer,
// Keep docks it. A faulted answer over a written product draws the kept pane's fault view (`Fault.tsx`), a framed one's frame its own (`FrameFault`). The rectangle is
// this component's, gone with a reload. On the phone the chips follow the pane strip's (`Phone.tsx`) and an answer opens
// in a sheet carrying Keep and Dismiss.
import { Minus, X } from "lucide-react";
import { useReducedMotion } from "motion/react";
import { useLayoutEffect, useRef, useState, useSyncExternalStore, type KeyboardEvent, type PointerEvent as ReactPointerEvent } from "react";
import { say, usePaneShown } from "@taji/plugin";
import { panes, PaneShown } from "@taji/plugin/host";
import { tipKeys } from "@taji/kit/shell/keymap";
import type { Answer, LayoutNode } from "@taji/kit/shell/layout";
import Act from "@taji/kit/ui/Act";
import Badge from "@taji/kit/ui/Badge";
import Corner, { type Size } from "@taji/kit/ui/Corner";
import { grabbed } from "@taji/kit/ui/drag";
import Float, { grow } from "@taji/kit/ui/Float";
import IconAct from "@taji/kit/ui/IconAct";
import PhoneSheet, { type Height } from "@taji/kit/ui/Sheet";
import { Reloadable } from "../failed";
import Fault, { storedTable, tabled, useTabled } from "./Fault";
import PaneState, { hidesBody } from "./PaneState";
import NotBuilt from "./NotBuilt";
import { AskPane, Reach, WrittenMark } from "./PaneHead";
import { installedName, writtenBy } from "./installed";
import { boxPx, closePaneAct, focusPane, followedChartOf, intoView, keepAnswer, moveBox, popupBox, refusedLine, wordOf, type Box } from "./layout";
import "./answers.css";

/** The frame's first width; its height is as much of the canvas as `popupBox` gives a popup. */
const FIRST: Size = { w: 480, h: Infinity };
/** The least a corner leaves the strip and the frame under it. */
const LEAST: Size = { w: 280, h: 200 };

const wordFor = (answer: Answer) => answer.title ?? wordOf(answer.kind);
const told = (post: Promise<string | null>) => void post.then((line) => line && say(line));
const keep = (deskId: string, paneId: number) => told(keepAnswer(deskId, paneId));
const dismiss = (deskId: string, paneId: number) => told(closePaneAct(deskId, paneId).then(refusedLine));

/** The shown answer's frame on screen; null while it is collapsed or there is none. */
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
const paneOf = (answer: Answer) => ({ paneId: answer.pane_id, kind: answer.kind, props: answer.props, title: answer.title, origin: answer.origin, state: answer.state, sentence: answer.sentence });

/** The answer's pane body, as the canvas draws a pane's: its condition's line (`PaneState`), a fault's view, or with Show as
 *  table its stored rows. The shown answer's frame is open here, so its keys act on it: each act names its key. */
function Body({ deskId, node, answer, shown }: { deskId: string; node: LayoutNode; answer: Answer; shown: boolean }) {
  useTabled();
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
      {!hidesBody(pane, kind, false) && <div className="pane-body">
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
              />
            </Reloadable>
          </PaneShown>
        )}
      </div>}
    </>
  );
}

/** Whether a frame draws the answer, which it keeps while hidden. */
const framed = ({ kind, state }: Answer) => state !== "fault" && (installedName(kind) !== null || writtenBy(kind) !== null);

/** The window's answers over a `canvas`-sized canvas: the strip, and the shown answer's frame unless collapsed. */
export default function Answers({ deskId, node, canvas }: { deskId: string; node: LayoutNode; canvas: Size }) {
  const answers = [...(node.answers ?? [])].sort((a, b) => a.at_utc - b.at_utc);
  const shown = answers.find((one) => one.pane_id === node.shown) ?? null;
  // The focus collapsed: a newly shown answer opens, and one focused again (the conversation's Pop out).
  const [collapsed, setCollapsed] = useState<string | null>(null);
  const focus = shown && `${shown.pane_id}@${shown.last_focus_utc}`;
  const [rect, setRect] = useState<Box | null>(null);
  const open = shown !== null && collapsed !== focus;
  const onScreen = usePaneShown();
  const still = useReducedMotion() ?? false;
  const strip = useRef<HTMLElement>(null);
  const frame = useRef<HTMLElement>(null);
  const glass = useRef<HTMLDivElement>(null);
  // The frame opens out of its chip, its pane and its glass as one, as the popup opens out of its dock app.
  const from = open ? shown.pane_id : null;
  useOpened(open && canvas.w > 0 ? `${deskId}/${shown.pane_id}` : null);
  useLayoutEffect(() => {
    if (from === null) return;
    const chip = strip.current?.querySelector(`[data-answer="${from}"]`) ?? null;
    const moving = grow([frame.current, glass.current], chip, still);
    return () => moving.forEach((one) => one.complete());
  }, [from, still]);
  if (answers.length === 0 || canvas.w === 0) return null;

  const at = popupBox(rect, FIRST, canvas, LEAST);
  const collapse = (focusChip: boolean) => {
    if (!shown) return;
    setCollapsed(focus);
    if (focusChip) strip.current?.querySelector<HTMLElement>(`[data-answer="${shown.pane_id}"]`)?.focus();
  };
  const onChip = (answer: Answer) => {
    if (answer.pane_id !== shown?.pane_id) return void focusPane(deskId, answer.pane_id);
    setCollapsed(open ? focus : null);
  };
  // After any menu open in the frame: a menu is portalled, so its Escape reaches here from outside and is its own.
  const onKey = (event: KeyboardEvent<HTMLDivElement>) => {
    if (event.key !== "Escape" || event.defaultPrevented || !open || !event.currentTarget.contains(event.target as Element)) return;
    event.preventDefault();
    collapse(true);
  };
  const press = (start: ReactPointerEvent<HTMLDivElement>) => {
    if (start.button === 0 && grabbed(start.target as Element)) moveBox(start, at, canvas, setRect, () => {});
  };
  const word = shown ? wordFor(shown) : "";
  const drawn = answers.filter((answer) => (open && answer.pane_id === shown.pane_id) || framed(answer));

  return (
    <div className="ans" data-eid="answers" style={boxPx(at)} onKeyDown={onKey}>
      <nav className="ans-strip" aria-label="Answers" ref={strip}>
        {answers.map((answer) => {
          const current = answer.pane_id === shown?.pane_id;
          return (
            <button
              key={answer.pane_id}
              type="button"
              className="ans-chip"
              data-eid={`answers.chip.${answer.pane_id}`}
              data-answer={answer.pane_id}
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
            const here = open && answer.pane_id === shown.pane_id;
            if (!here)
              return (
                <section key={answer.pane_id} className="pane ans-frame" inert>
                  {/* In the head's place, so the body keeps its own and is not mounted again. */}
                  {null}
                  <Body deskId={deskId} node={node} answer={answer} shown={false} />
                </section>
              );
            return (
              <section key={answer.pane_id} className="pane ans-frame" ref={frame} id={`${deskId}-answer`} data-eid="answer" data-pane-id={answer.pane_id} data-kind={answer.kind} aria-label={word}>
                <div className="pane-head" data-drag="" onPointerDown={press}>
                  <WrittenMark kind={answer.kind} />
                  <span className="ph-kind" data-eid="answer.title">
                    {word}
                  </span>
                  <Badge badge={answer.badge} />
                  <Reach deskId={deskId} kind={answer.kind} props={answer.props} origin={answer.origin} here onSaid={say} />
                  <span className="ans-gap" />
                  <AskPane deskId={deskId} pane={paneOf(answer)} word={word} here onSaid={say} />
                  <IconAct label="Collapse" eid="answer.collapse" icon={Minus} onClick={() => collapse(true)} />
                  <Act eid="answer.keep" data-tip="Dock it in this layout" {...tipKeys("keep")} onClick={() => keep(deskId, answer.pane_id)}>
                    Keep
                  </Act>
                  <IconAct label="Dismiss" eid="answer.dismiss" icon={X} onClick={() => dismiss(deskId, answer.pane_id)} />
                </div>
                <Body deskId={deskId} node={node} answer={answer} shown={onScreen} />
                <Corner
                  eid="answer.resize"
                  name={`Resize ${word}`}
                  size={at}
                  least={LEAST}
                  room={() => ({ w: canvas.w - at.x, h: canvas.h - at.y })}
                  onLive={(size) => size && setRect({ ...at, ...size })}
                  onCommit={(size) => setRect(size && { ...at, ...size })}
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
