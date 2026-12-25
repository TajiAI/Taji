// The call: a bar over each composer of the bound conversation (mounted in `ComposerTriggers`), and the dock, a pill at the
// window's bottom right while a call is on and no composer is drawn (`ComposerLayer` mounts it). Both draw the state `VoiceLayer` holds and
// dispatch its acts; mute is state here, which playback reads, and speed the kept `voice.speed` Settings also sets. Every time is `performance.now()` ms, as the state's.
import { Popover } from "@base-ui/react/popover";
import { Maximize2, Mic, MicOff, Minimize2, PhoneOff, Volume2, VolumeOff } from "lucide-react";
import { createContext, Fragment, useContext, useEffect, useId, useLayoutEffect, useReducer, useRef, useState, type CSSProperties, type PointerEvent as ReactPointerEvent } from "react";
import { tipKeys } from "@taji/kit/shell/keymap";
import Act from "@taji/kit/ui/Act";
import { within, type Point } from "@taji/kit/ui/drag";
import Float from "@taji/kit/ui/Float";
import IconAct from "@taji/kit/ui/IconAct";
import { PopoverPop, PopoverTrigger } from "@taji/kit/ui/Pop";
import { Updown } from "@taji/kit/ui/Select";
import { LiveOrb } from "../shell/Orb";
import { Dots } from "./Dots";
import { showAgent } from "./place";
import { keepSpeed, useSpeed, useVoice } from "./VoiceLayer";
import { CUT_SHOWN, DROP_SHOWN, type Line, type On, SPEEDS, STILL_CONNECTING, statusOf, type VoiceState } from "./voiceState";

/** The user's line stays this long after it ends, then fades as long (`--dur-heard`). */
const HELD = 700;
/** Scrolled back to within this of the bottom, the reply area follows the live word again. */
const BOTTOM = 16;
/** The dock moves only once the pointer has: a press that stays put is a click. */
const DRAG = 4;

/** How many of a line's `words` are lit: its played share of its received audio; every word with the voice muted, as
 *  nothing then paces it, but a cut line stays where it stopped. */
export function litOf(line: Line, words: number, muted: boolean): number {
  if (muted && !line.cut) return words;
  return line.received > 0 ? Math.min(words, Math.round((line.played / line.received) * words)) : 0;
}

/** When what the bar draws next changes by the clock alone: the timer's next second, a status's turn, the heard line's fade. */
function nextOf(state: VoiceState, now: number): number | null {
  if (state.at === "opening") return state.asking ? null : state.since + STILL_CONNECTING;
  if (state.at !== "on") return null;
  const { readyAt, status, heard } = state;
  const times = [readyAt + 1_000 * (Math.floor((now - readyAt) / 1_000) + 1)];
  if (status.state === "reconnecting") times.push(status.since + (status.cut ? CUT_SHOWN : DROP_SHOWN));
  if (heard?.end != null) times.push(heard.end + HELD, heard.end + 2 * HELD);
  return Math.min(...times.filter((at) => at > now));
}

/** The clock read at render, and a render again at the next time `next` names. */
function useNow(state: VoiceState): number {
  const [, wake] = useReducer((n: number) => n + 1, 0);
  const now = performance.now();
  const at = nextOf(state, now);
  useEffect(() => {
    if (at === null) return;
    const timer = setTimeout(wake, at - performance.now());
    return () => clearTimeout(timer);
  }, [at]);
  return now;
}

const speedWord = (speed: number) => `${speed}x`;
const wordsOf = (text: string) => text.split(/\s+/).filter(Boolean);
const leadOf = (text: string) => /^.*?[.!?](?=\s|$)/s.exec(text)?.[0] ?? text;
const clockOf = (ms: number) => {
  const s = Math.max(0, Math.floor(ms / 1_000));
  return `${Math.floor(s / 60)}:${String(s % 60).padStart(2, "0")}`;
};

/** Whether the composers under it are on screen: the conversation stays mounted while hidden (`Agent.tsx`), and a hidden
 *  composer's bar must not keep the dock away. */
export const ComposerDrawn = createContext(true);

/** Above the composer while a call is opening or on; counted while its composer is drawn, so the layer knows when none is. */
export function VoiceBar() {
  const { state, shown, bar } = useVoice();
  const drawn = useContext(ComposerDrawn);
  useEffect(() => (drawn ? bar() : undefined), [bar, drawn]);
  if (!shown || state.at === "off") return null;
  return <Bar state={state} />;
}

function Bar({ state }: { state: Exclude<VoiceState, { at: "off" }> }) {
  const { toggle, dispatch } = useVoice();
  const now = useNow(state);
  const status = statusOf(state, now);
  const on = state.at === "on" ? state : null;
  const heard = on?.heard && (on.heard.end === null || now < on.heard.end + 2 * HELD) ? on.heard : null;
  const time = on && clockOf(now - on.readyAt);
  return (
    // The section is the narrow breakpoints' container, so they measure the bar's whole width; the card inside draws it.
    <section className="vb" data-eid="agent.voice.bar" aria-label="Voice call">
      <div className="vb-card">
        <div className="vb-head">
          <Chip you={heard !== null} />
          {status ? (
            <span className="vb-status" role="status">
              <i className="spin" aria-hidden="true" />
              <span>{status}</span>
            </span>
          ) : (
            time && (
              <span className="vb-timer num" role="timer" data-eid="agent.voice.timer" aria-label={`Voice, ${time}`}>
                {time}
              </span>
            )
          )}
          <span className="vb-acts">
            {on && (
              <>
                <MicAct on={on} />
                <IconAct
                  className="vb-sound"
                  label="Mute voice"
                  eid="agent.voice.sound"
                  icon={on.voiceMuted ? VolumeOff : Volume2}
                  aria-pressed={on.voiceMuted}
                  {...tipKeys("voiceSound")}
                  onClick={() => dispatch({ type: "mute", what: "voice", on: !on.voiceMuted })}
                />
                <Speed />
                <IconAct
                  label={on.minimized ? "Expand" : "Minimize"}
                  eid="agent.voice.minimize"
                  icon={on.minimized ? Maximize2 : Minimize2}
                  onClick={() => dispatch({ type: "minimize", on: !on.minimized })}
                />
              </>
            )}
            <i className="vb-div" aria-hidden="true" />
            <End eid="agent.voice.end" onEnd={toggle} />
          </span>
        </div>
        {on && !on.minimized && <Reply on={on} heard={heard} fading={heard?.end != null && now >= heard.end + HELD} />}
      </div>
    </section>
  );
}

/** "You" with a mic while the user's line shows; else "Taji" with three bars on the playback level the layer writes. */
function Chip({ you }: { you: boolean }) {
  const { meters } = useVoice();
  return (
    <span className="vb-chip" data-eid="agent.voice.chip">
      {you ? (
        <Mic size={14} strokeWidth={1.75} aria-hidden="true" />
      ) : (
        <span
          className="vb-meter"
          aria-hidden="true"
          ref={(meter) => {
            if (!meter) return;
            meters.add(meter);
            return () => void meters.delete(meter);
          }}
        >
          <i />
          <i />
          <i />
        </span>
      )}
      <span className="vb-chip-word">{you ? "You" : "Taji"}</span>
    </span>
  );
}

function MicAct({ on }: { on: On }) {
  const { dispatch } = useVoice();
  return (
    <IconAct
      className="vb-mic"
      label="Mute mic"
      eid="agent.voice.mic"
      icon={on.micMuted ? MicOff : Mic}
      aria-pressed={on.micMuted}
      {...tipKeys("voiceMic")}
      onClick={() => dispatch({ type: "mute", what: "mic", on: !on.micMuted })}
    />
  );
}

function End({ eid, onEnd }: { eid: string; onEnd: () => void }) {
  return (
    <Act variant="danger" eid={eid} className="vb-end" aria-label="End" data-tip="End" onClick={onEnd}>
      <PhoneOff size={16} strokeWidth={1.75} aria-hidden="true" />
      <span className="vb-end-word">End</span>
    </Act>
  );
}

/** The pill and its popover: Settings' stops on a range, the pick read out, kept and applied at once. */
function Speed() {
  const speed = useSpeed();
  const word = speedWord(speed);
  const index = SPEEDS.indexOf(speed);
  const named = useId();
  return (
    <Popover.Root>
      <PopoverTrigger className="select vb-speed" data-eid="agent.voice.speed" aria-labelledby={`${named}-word ${named}-shown`} data-tip="Voice speed">
        <span id={`${named}-word`} hidden>
          Voice speed
        </span>
        <span className="select-v num" id={`${named}-shown`}>
          {word}
        </span>
        <Updown />
      </PopoverTrigger>
      <PopoverPop side="top" align="end" className="vb-speeds" data-eid="agent.voice.speed.pop">
        <div className="vb-speeds-head">
          <Popover.Title className="vb-speeds-title">Voice speed</Popover.Title>
          <output className="num" data-eid="agent.voice.speed.readout">
            {word}
          </output>
        </div>
        <input
          type="range"
          className="vb-range"
          data-eid="agent.voice.speed.range"
          aria-label="Voice speed"
          aria-valuetext={word}
          min={0}
          max={SPEEDS.length - 1}
          step={1}
          value={index}
          style={{ "--pct": `${(index / (SPEEDS.length - 1)) * 100}%` } as CSSProperties}
          onChange={(event) => keepSpeed(SPEEDS[Number(event.target.value)]!)}
        />
        <div className="vb-stops num" aria-hidden="true">
          {SPEEDS.map((stop) => (
            <span key={stop} data-on={stop === speed || undefined}>
              {speedWord(stop)}
            </span>
          ))}
        </div>
      </PopoverPop>
    </Popover.Root>
  );
}

/** The first that applies: the user's line, the voice's lines lit as played, Working, Listening. Follows the live word
 *  until a wheel or a touch, and again once scrolled back to the bottom. */
function Reply({ on, heard, fading }: { on: On; heard: On["heard"]; fading: boolean }) {
  const box = useRef<HTMLDivElement>(null);
  const [following, setFollowing] = useState(true);
  const lines = on.replies.filter((line) => line.text);
  useLayoutEffect(() => {
    const area = box.current;
    if (!following || !area) return;
    const live = [...area.querySelectorAll<HTMLElement>("[data-lit]")].at(-1);
    area.scrollTop = live ? Math.max(0, live.offsetTop + live.offsetHeight - area.clientHeight) : 0;
  });
  return (
    <div
      ref={box}
      className="vb-reply"
      data-eid="agent.voice.reply"
      aria-live="polite"
      data-following={following || undefined}
      onWheel={() => setFollowing(false)}
      onTouchStart={() => setFollowing(false)}
      onScroll={(event) => {
        const area = event.currentTarget;
        if (!following && area.scrollHeight - area.scrollTop - area.clientHeight <= BOTTOM) setFollowing(true);
      }}
    >
      {heard ? (
        <p className="vb-heard" data-fading={fading || undefined}>
          {heard.text}
        </p>
      ) : lines.length ? (
        lines.map((line, i) => <Said key={line.id} line={line} lead={i === 0} muted={on.voiceMuted} />)
      ) : on.working ? (
        <p className="vb-quiet">
          Working
          <Dots />
        </p>
      ) : (
        <p className="vb-quiet">Listening. Ask anything.</p>
      )}
    </div>
  );
}

/** One of the voice's lines, each word lit once played; the first line's first sentence is the lead. */
function Said({ line, lead, muted }: { line: Line; lead: boolean; muted: boolean }) {
  const words = wordsOf(line.text);
  const lit = litOf(line, words.length, muted);
  const head = lead ? wordsOf(leadOf(line.text)).length : 0;
  const run = (from: number, to: number) =>
    words.slice(from, to).map((word, i) => (
      <Fragment key={from + i}>
        {i > 0 && " "}
        <span data-lit={from + i < lit || undefined}>{word}</span>
      </Fragment>
    ));
  return (
    <>
      {head > 0 && <p className="vb-lead">{run(0, head)}</p>}
      {head < words.length && <p className="vb-body">{run(head, words.length)}</p>}
    </>
  );
}

/** Where no composer is drawn while a call is on. */
export function VoiceDock() {
  const { state, shown, bars } = useVoice();
  if (!shown || state.at !== "on" || bars > 0) return null;
  return <Dock on={state} />;
}

/** The orb back to the conversation, Mute mic and End. It drags, as a fixed pill could cover a trading control; a
 *  double-click puts it back, and its place is not kept. */
function Dock({ on }: { on: On }) {
  const { toggle } = useVoice();
  const pill = useRef<HTMLDivElement>(null);
  const at = useRef<Point>({ x: 0, y: 0 });
  const put = (to: Point) => {
    at.current = to;
    pill.current!.style.translate = to.x || to.y ? `${to.x}px ${to.y}px` : "";
  };
  const press = (down: ReactPointerEvent<HTMLDivElement>) => {
    if (down.button !== 0) return;
    const pane = down.currentTarget;
    const from = at.current;
    const box = pane.getBoundingClientRect();
    let moved = false;
    const move = (next: PointerEvent) => {
      const dx = next.clientX - down.clientX;
      const dy = next.clientY - down.clientY;
      if (!moved && Math.hypot(dx, dy) < DRAG) return;
      moved = true;
      put(within({ x: from.x + dx, y: from.y + dy }, from, box, { width: innerWidth, height: innerHeight }));
    };
    const up = (event: PointerEvent) => {
      removeEventListener("pointermove", move);
      removeEventListener("pointerup", up);
      removeEventListener("pointercancel", up);
      // A drag released over the pill is no press: the click it makes next is swallowed.
      if (moved && pane.contains(event.target as Node))
        pane.addEventListener("click", (click) => (click.stopPropagation(), click.preventDefault()), { capture: true, once: true });
    };
    addEventListener("pointermove", move);
    addEventListener("pointerup", up);
    addEventListener("pointercancel", up);
  };
  return (
    <Float ref={pill} corner="--r-capsule" className="vb-dock" data-eid="agent.voice.dock" role="group" aria-label="Voice call" onPointerDown={press} onDoubleClick={() => put({ x: 0, y: 0 })}>
      <button type="button" className="vb-orb" data-eid="agent.voice.dock.back" aria-label="Back to the conversation" data-tip="Back to the conversation" onClick={() => showAgent("float")}>
        <LiveOrb size={28} live working={on.working} />
      </button>
      <MicAct on={on} />
      <End eid="agent.voice.dock.end" onEnd={toggle} />
    </Float>
  );
}
