// Voice in the composer: one toggle at the right end of its row, drawn from the state `VoiceLayer` holds above every
// composer, so a session outlives the composer that turned it on. The call bar over each composer, or the dock where none
// is drawn, draws the call (`VoiceBar.tsx`); an end's notice is all else the composer draws.
import { AudioLines, CircleAlert, X } from "lucide-react";
import { createContext, useContext, useEffect, useMemo, useReducer, useRef, useState, useSyncExternalStore, type Dispatch, type PropsWithChildren } from "react";
import type { components } from "@taji/wire";
import { keep, onSettings, setting, useNode } from "@taji/plugin";
import { openView, unlockAgain } from "@taji/plugin/window";
import { is, tipKeys, useKeymap } from "@taji/kit/shell/keymap";
import IconAct from "@taji/kit/ui/IconAct";
import Said, { useSaid } from "@taji/kit/ui/Said";
import { type Call, callStep, type Ended, type Hears, OFF, opener, type Session, type Speed, speedOf, statusOf, step, type VoiceEvent, type VoiceState } from "./voiceState";
import { useWakeLock } from "../shell/wakeLock";
import { useChats } from "./chats";
import { chime } from "./chimes";
import VoicePicker from "./VoicePicker";
import "./agent.css";
import Act from "@taji/kit/ui/Act";

type VoiceRow = components["schemas"]["VoiceProvider"];

/** `bars`: the call bars on screen, one a drawn composer (`VoiceBar`), which `bar` counts until the returned release.
 *  `call`: what the last call said, kept until `forget`, the next call or a reload. */
type Voice = { state: VoiceState; shown: boolean; bars: number; call: Call | null; toggle(): void; choose(): void; dismiss(): void; forget(): void; dispatch: Dispatch<VoiceEvent>; bar(): () => void; meters: Set<HTMLElement> };

const VoiceContext = createContext<Voice>({ state: OFF, shown: false, bars: 0, call: null, toggle: () => {}, choose: () => {}, dismiss: () => {}, forget: () => {}, dispatch: () => {}, bar: () => () => {}, meters: new Set() });

export const useVoice = () => useContext(VoiceContext);

// Levels are RMS of speech, mostly under 0.2; the icon's bars reach full at 1/6.
const GAIN = 6;
const HEARING = 0.15;
// Chunks (25 a second) the input stays below `HEARING` before `data-hearing` goes: a pause inside a sentence does not flicker it.
const QUIET = 10;

let mounted: { toggle(): void; shown: boolean } | null = null;

let calling = false;
const watchers = new Set<() => void>();
const publish = (on: boolean) => {
  if (calling === on) return;
  calling = on;
  for (const watch of watchers) watch();
};
const watchCalling = (watch: () => void) => {
  watchers.add(watch);
  return () => void watchers.delete(watch);
};
const isCalling = () => calling;

/** Whether a call is opening or on, for components outside the layer (Settings is not inside the composer's). */
export const useCalling = () => useSyncExternalStore(watchCalling, isCalling, isCalling);

/** The mounted layer's toggle, for the voice key: nothing while no layer is mounted or no toggle is shown. */
export const toggleVoice = () => {
  if (mounted?.shown) mounted.toggle();
};

/** Every 2 s from the first, while a call opens or the bar shows it reconnecting. */
const RING_FIRST = 1_000;
const RING_EVERY = 2_000;

/** Settings' Provider: a provider's id, or `off`; unset, the first linked provider. */
export const PROVIDER_KEY = "voice.provider";
const SET_OFF: Ended = { reason: "off", say: "Voice is off: its provider is set to Off in Settings." };

/** The provider a call opens on: the kept one where it is linked, else the first linked; `off` while Provider is Off. */
export function providerOf(rows: VoiceRow[], kept = setting<string | null>(PROVIDER_KEY, null)): VoiceRow | "off" | undefined {
  if (kept === "off") return "off";
  const linked = rows.filter((row) => row.state === "linked");
  return linked.find((row) => row.id === kept) ?? linked[0];
}
const keptKey = (row: VoiceRow) => `voice.${row.id}.voice`;

/** The speed every call plays at, one setting for the call bar and Settings; a change applies to a call at once. */
const keptSpeed = () => speedOf(setting<number>("voice.speed", 1));
export const useSpeed = () => useSyncExternalStore(onSettings, keptSpeed, keptSpeed);
export const keepSpeed = (speed: Speed) => keep("voice.speed", speed);

/** The session and its state for `desk`'s composers; closes the session when it unmounts. */
export function VoiceLayer({ desk, children }: PropsWithChildren<{ desk: string | null }>) {
  const [state, dispatch] = useReducer(step, OFF);
  const [call, record] = useReducer(callStep, null);
  const [bars, setBars] = useState(0);
  const rows = useNode<VoiceRow[]>("voice").data ?? [];
  const rowsNow = useRef(rows);
  rowsNow.current = rows;
  const stateNow = useRef<VoiceState>(OFF);
  // The call's start, which Use in the picker makes once it keeps the voice.
  const begun = useRef<(provider: string | undefined) => void>(() => {});
  const [picking, pick] = useState<VoiceRow | null>(null);
  const session = useRef<Session | null>(null);
  // The current session's own token: its callbacks after a close or an end find another and are dropped.
  const live = useRef<object | null>(null);
  // The desk last sent, opened on or re-bound to: the kernel binds what it was asked last.
  const asked = useRef<string | null>(null);
  const deskNow = useRef(desk);
  deskNow.current = desk;
  const meters = useRef(new Set<HTMLElement>()).current;
  const hearing = useRef({ on: false, quiet: 0 });
  const working = useChats(desk).some((chat) => chat.hand?.state === "working");
  const workingNow = useRef(working);
  workingNow.current = working;
  const latest = useRef({ toggle: () => {}, shown: false }).current;

  const drop = () => {
    const was = session.current;
    session.current = live.current = asked.current = null;
    hearing.current = { on: false, quiet: 0 };
    for (const meter of meters) {
      meter.style.removeProperty("--in");
      meter.style.removeProperty("--out");
      meter.removeAttribute("data-hearing");
    }
    return was;
  };

  const voice = useMemo<Omit<Voice, "state" | "shown" | "bars" | "call">>(() => {
    const begin = (provider: string | undefined) => {
      const open = opener();
      const on = deskNow.current;
      if (!open || on === null) return;
      const token = {};
      live.current = token;
      const mine = () => live.current === token;
      const hears: Hears = {
        ready: (ready) => {
          if (!mine()) return;
          record({ type: "ready", at: performance.now() });
          dispatch({ type: "ready", ready, at: performance.now(), working: workingNow.current });
        },
        caption: (role, id, text, final) => {
          if (!mine()) return;
          record({ type: "caption", role, id, text, at: performance.now() });
          dispatch({ type: "caption", role, id, text, final, at: performance.now() });
        },
        audio: (id, ms) => {
          if (!mine()) return;
          record({ type: "audio", id, ms });
          dispatch({ type: "audio", id, ms });
        },
        played: (id, ms) => {
          if (!mine()) return;
          record({ type: "played", id, ms });
          dispatch({ type: "played", id, ms });
        },
        cut: () => {
          if (!mine()) return;
          record({ type: "cut" });
          dispatch({ type: "cut" });
        },
        status: (state, cut) => void (mine() && dispatch({ type: "status", state, cut, at: performance.now() })),
        level: (input, output) => {
          if (!mine()) return;
          const heard = Math.min(1, input * GAIN);
          const was = hearing.current;
          if (heard >= HEARING) hearing.current = { on: true, quiet: 0 };
          else if (was.on) hearing.current = was.quiet + 1 >= QUIET ? { on: false, quiet: 0 } : { on: true, quiet: was.quiet + 1 };
          for (const meter of meters) {
            meter.style.setProperty("--in", String(heard));
            meter.style.setProperty("--out", String(Math.min(1, output * GAIN)));
            meter.toggleAttribute("data-hearing", hearing.current.on);
          }
        },
        speaking: (on) => void (mine() && dispatch({ type: "speaking", on })),
        ended: (ended: Ended) => {
          if (!mine()) return;
          drop();
          record({ type: "end", at: performance.now() });
          dispatch({ type: "ended", ended });
        },
      };
      record({ type: "clear" });
      dispatch({ type: "open", at: performance.now() });
      asked.current = on;
      session.current = open(on, hears, provider);
    };
    const toggle = () => {
      if (live.current) {
        drop()?.close();
        record({ type: "end", at: performance.now() });
        dispatch({ type: "off" });
        return;
      }
      const row = providerOf(rowsNow.current);
      if (row === "off") return dispatch({ type: "ended", ended: SET_OFF });
      // The first start lets the user hear the voices before the call is made with one.
      if (row && opener() && deskNow.current !== null && row.voices.length > 0 && !row.voices.some((one) => one.id === setting<string | null>(keptKey(row), null))) pick(row);
      else begin(row?.id);
    };
    const choose = () => {
      const row = providerOf(rowsNow.current);
      if (row && row !== "off") pick(row);
    };
    const bar = () => {
      setBars((n) => n + 1);
      return () => setBars((n) => n - 1);
    };
    begun.current = begin;
    return { toggle, choose, dismiss: () => dispatch({ type: "dismiss" }), forget: () => record({ type: "clear" }), dispatch, bar, meters };
  }, []);

  stateNow.current = state;
  useWakeLock(state.at === "on");

  const was = useRef(state.at);
  const reason = state.at === "off" ? state.said?.reason : undefined;
  useEffect(() => {
    const before = was.current;
    was.current = state.at;
    if (state.at === "on" && before !== "on") chime("ready");
    else if (state.at === "off" && before !== "off") {
      if (reason && reason !== "hung_up" && reason !== "idle") chime("error");
      else if (before === "on") chime("end");
    }
  }, [state.at, reason]);

  const ringing = state.at === "opening" || (state.at === "on" && state.status.state === "reconnecting");
  useEffect(() => {
    if (!ringing) return;
    let timer: ReturnType<typeof setTimeout>;
    const ring = () => {
      const now = stateNow.current;
      if (now.at === "opening" || (now.at === "on" && !now.speaking && statusOf(now, performance.now()) !== null)) chime("ring");
      timer = setTimeout(ring, RING_EVERY);
    };
    timer = setTimeout(ring, RING_FIRST);
    return () => clearTimeout(timer);
  }, [ringing]);

  // Capture phase, so the keys act from the composer's field; off a call ⌥M types as usual.
  useEffect(() => {
    if (state.at !== "on") return;
    const press = (event: KeyboardEvent) => {
      const what = is(event, "voiceMic") ? "mic" : is(event, "voiceSound") ? "voice" : null;
      if (!what) return;
      event.preventDefault();
      const now = stateNow.current;
      if (now.at === "on") dispatch({ type: "mute", what, on: !(what === "mic" ? now.micMuted : now.voiceMuted) });
    };
    window.addEventListener("keydown", press, true);
    return () => window.removeEventListener("keydown", press, true);
  }, [state.at]);

  useEffect(() => dispatch({ type: "working", on: working }), [working]);
  useEffect(() => publish(state.at !== "off"), [state.at]);

  // The voice's own `open_desk` binds in the kernel before the screen moves; the re-bind this then sends finds the same chat, whose relay is kept.
  useEffect(() => {
    if (state.at !== "on" || desk === null || desk === asked.current) return;
    asked.current = desk;
    session.current?.rebind(desk);
  }, [desk, state.at]);
  const muted = state.at === "on" && state.micMuted;
  useEffect(() => session.current?.mute(muted), [muted]);
  const silent = state.at === "on" && state.voiceMuted;
  useEffect(() => session.current?.muteVoice(silent), [silent]);
  const kept = useSpeed();
  const speed = state.at === "on" ? kept : 1;
  useEffect(() => session.current?.speed(speed), [speed]);
  useEffect(() => {
    mounted = latest;
    return () => {
      if (mounted === latest) mounted = null;
      publish(false);
      drop()?.close();
    };
  }, []);

  const shown = opener() !== null && desk !== null && rows.length > 0;
  latest.toggle = voice.toggle;
  latest.shown = shown;
  const value = useMemo(() => ({ ...voice, state, shown, bars, call }), [voice, state, shown, bars, call]);
  return (
    <VoiceContext.Provider value={value}>
      {children}
      {picking && (
        <VoicePicker
          provider={picking}
          voices={picking.voices}
          kept={setting<string | null>(keptKey(picking), null)}
          onUse={(id) => {
            keep(keptKey(picking), id);
            pick(null);
            begun.current(picking.id);
          }}
          onClose={() => pick(null)}
        />
      )}
    </VoiceContext.Provider>
  );
}

/** Turns voice on or off, last in the composer's row: its icon's bars follow what the microphone hears and what the voice says. */
export function VoiceToggle() {
  useKeymap();
  const { state, shown, toggle, meters } = useVoice();
  const [said, say] = useSaid();
  const was = useRef(state.at);
  useEffect(() => {
    const before = was.current;
    was.current = state.at;
    if (state.at === "on" && before === "opening") say(`Voice on. ${state.name} is listening.`);
    // An end sets `said`, which `VoiceNotice` alerts; only the user's own off is said here.
    else if (state.at === "off" && before !== "off" && !state.said) say("Voice off.");
  }, [state.at]);
  if (!shown) return null;
  const tip = state.at === "opening" ? "Voice: connecting" : state.at === "on" ? `Voice on: ${state.name} is listening` : undefined;
  return (
    <>
      <IconAct
        className="vc-toggle"
        label="Voice"
        eid="agent.voice"
        icon={AudioLines}
        tip={tip}
        {...tipKeys("voice")}
        aria-pressed={state.at !== "off"}
        aria-busy={state.at === "opening" || undefined}
        data-at={state.at === "off" ? undefined : state.at}
        data-speaking={(state.at === "on" && state.speaking) || undefined}
        onClick={toggle}
        ref={(meter) => {
          if (!meter) return;
          meters.add(meter);
          return () => void meters.delete(meter);
        }}
      />
      <Said className="said-unseen" said={said} />
    </>
  );
}

/** How the last session ended, inside the composer's box over its queue, with the one act back. */
export function VoiceNotice() {
  const { state, shown, toggle, choose, dismiss } = useVoice();
  // The user heard the goodbye.
  if (!shown || state.at !== "off" || !state.said || state.said.reason === "hung_up" || state.said.reason === "idle") return null;
  return (
    <div className="vc-said" data-eid="agent.voice.said">
      <CircleAlert size={16} strokeWidth={1.75} aria-hidden="true" />
      <p role="alert">{state.said.say}</p>
      <EndedAct reason={state.said.reason} toggle={toggle} choose={choose} />
      <IconAct label="Dismiss" eid="agent.voice.dismiss" icon={X} onClick={dismiss} />
    </div>
  );
}

/** The one act an end offers: the way back from its reason. */
function EndedAct({ reason, toggle, choose }: { reason: Ended["reason"]; toggle: () => void; choose: () => void }) {
  const [word, act] =
    reason === "not_linked" || reason === "off" ? ["Open Settings", () => openView("settings")] : reason === "vault_locked" ? ["Unlock", unlockAgain] : reason === "voice" ? ["Choose a voice", choose] : ["Turn voice on", toggle];
  return (
    <Act eid="agent.voice.act" onClick={act}>
      {word}
    </Act>
  );
}
