// Voice in the window as a state: what the composer's toggle, the call bar and its reply area draw (`VoiceLayer.tsx`),
// stepped by the session's events and the user's acts, and the seat of the session's opener. Every time here (`at`,
// `since`, `readyAt`, `end`) is `performance.now()` milliseconds: a monotonic clock, which a scene's fixed wall clock leaves running.
import type { components } from "@taji/wire";

type Schemas = components["schemas"];

/** How a session ended: the kernel's `ended` reasons, and the page's own `microphone` (refused or unplugged), `closed` (the
 *  socket lost) and `off` (Settings' Provider is Off, so none opened). */
export type Ended = { reason: Schemas["VoiceEnded"]["reason"] | "microphone" | "closed" | "off"; say: string };
export type Ready = { provider: string; name: string; voice: string; desk: string; session: string };
export type Role = Schemas["VoiceCaption"]["role"];
export type Hears = {
  ready(ready: Ready): void;
  /** An utterance whole so far; `final` once it is done. */
  caption(role: Role, id: string, text: string, final: boolean): void;
  /** `ms` more of utterance `id`'s audio arrived. */
  audio(id: string, ms: number): void;
  /** The player has played `ms` of utterance `id`'s audio in all. */
  played(id: string, ms: number): void;
  cut(): void;
  status(state: Status["state"], cut: boolean): void;
  level(input: number, output: number): void; // RMS, 0..1
  speaking(on: boolean): void;
  ended(ended: Ended): void;
};
/** `mute` the microphone, `muteVoice` the playback; `speed` one of `SPEEDS`, applied at once. */
export type Session = { rebind(desk: string): void; mute(on: boolean): void; muteVoice(on: boolean): void; speed(speed: number): void; close(): void };
export type Open = (desk: string, hears: Hears, provider?: string) => Session;

/** The playback speeds the call bar offers; a kept value off them reads as 1. */
export const SPEEDS = [0.75, 1, 1.25, 1.5, 1.75, 2] as const;
export type Speed = (typeof SPEEDS)[number];
export const speedOf = (kept: number): Speed => SPEEDS.find((stop) => stop === kept) ?? 1;

/** The provider's connection: reconnecting `since`, `cut` when a reply was cut by the drop. */
export type Status = { state: "listening" } | { state: "reconnecting"; since: number; cut: boolean };
/** The user's line as heard; `end` once it is final. */
export type Heard = { id: string; text: string; end: number | null };
/** One of the voice's lines: audio `received` and `played` in ms, so the lit words are `played / received` of them; `cut` freezes it. */
export type Line = { id: string; text: string; received: number; played: number; cut: boolean };
export type On = {
  at: "on";
  provider: string;
  name: string;
  voice: string;
  desk: string;
  readyAt: number;
  status: Status;
  speaking: boolean;
  micMuted: boolean;
  voiceMuted: boolean;
  speed: Speed;
  minimized: boolean;
  heard: Heard | null;
  /** The voice's lines since the user's last. */
  replies: Line[];
  /** The bound chat is working. */
  working: boolean;
};
/** `asking`: the system's microphone prompt is up. */
export type VoiceState = { at: "off"; said: Ended | null } | { at: "opening"; since: number; asking: boolean } | On;
export type VoiceEvent =
  | { type: "open"; at: number }
  | { type: "asking"; on: boolean }
  | { type: "off" }
  | { type: "dismiss" }
  /** `speed` the kept one and `working` the chat's, as the layer holds them at ready. */
  | { type: "ready"; ready: Ready; at: number; speed: number; working: boolean }
  | { type: "speaking"; on: boolean }
  | { type: "caption"; role: Role; id: string; text: string; final: boolean; at: number }
  | { type: "audio"; id: string; ms: number }
  | { type: "played"; id: string; ms: number }
  | { type: "cut" }
  | { type: "status"; state: Status["state"]; cut: boolean; at: number }
  | { type: "mute"; what: "mic" | "voice"; on: boolean }
  | { type: "speed"; speed: number }
  | { type: "minimize"; on: boolean }
  | { type: "working"; on: boolean }
  | { type: "ended"; ended: Ended };

export const OFF: VoiceState = { at: "off", said: null };
const LISTENING: Status = { state: "listening" };

/** `lines` with utterance `id`'s line changed by `change`, appended when new. */
function upsert(lines: Line[], id: string, change: (line: Line) => Line): Line[] {
  const at = lines.findIndex((line) => line.id === id);
  if (at < 0) return [...lines, change({ id, text: "", received: 0, played: 0, cut: false })];
  return lines.map((line, i) => (i === at ? change(line) : line));
}

export function step(state: VoiceState, event: VoiceEvent): VoiceState {
  switch (event.type) {
    case "ended":
      return { at: "off", said: event.ended };
    case "open":
      return state.at === "off" ? { at: "opening", since: event.at, asking: false } : state;
    case "asking":
      return state.at === "opening" ? { ...state, asking: event.on } : state;
    case "off":
      return state.at === "off" ? state : OFF;
    case "dismiss":
      return state.at === "off" ? OFF : state;
    case "ready": {
      const { provider, name, voice, desk } = event.ready;
      if (state.at === "on") return { ...state, provider, name, voice, desk };
      if (state.at === "off") return state;
      return {
        at: "on",
        provider,
        name,
        voice,
        desk,
        readyAt: event.at,
        status: LISTENING,
        speaking: false,
        micMuted: false,
        voiceMuted: false,
        speed: speedOf(event.speed),
        minimized: false,
        heard: null,
        replies: [],
        working: event.working,
      };
    }
  }
  if (state.at !== "on") return state;
  switch (event.type) {
    case "speaking":
      return { ...state, speaking: event.on };
    case "caption": {
      const { id, text } = event;
      if (event.role === "agent") return state;
      if (event.role === "voice") return { ...state, replies: upsert(state.replies, id, (line) => ({ ...line, text })) };
      const end = event.final ? event.at : null;
      if (state.heard?.id === id) return { ...state, heard: { id, text, end } };
      return { ...state, heard: { id, text, end }, replies: [] };
    }
    case "audio":
      return { ...state, status: LISTENING, replies: upsert(state.replies, event.id, (line) => ({ ...line, received: line.received + event.ms })) };
    case "played":
      if (!state.replies.some((line) => line.id === event.id)) return state;
      return { ...state, replies: upsert(state.replies, event.id, (line) => ({ ...line, played: event.ms })) };
    case "cut": {
      const at = state.replies.findLastIndex((line) => line.played < line.received);
      if (at < 0) return state;
      return { ...state, replies: state.replies.map((line, i) => (i === at ? { ...line, cut: true } : line)) };
    }
    case "status":
      return { ...state, status: event.state === "listening" ? LISTENING : { state: "reconnecting", since: event.at, cut: event.cut } };
    case "mute":
      return event.what === "mic" ? { ...state, micMuted: event.on } : { ...state, voiceMuted: event.on };
    case "speed":
      return { ...state, speed: speedOf(event.speed) };
    case "minimize":
      return { ...state, minimized: event.on };
    case "working":
      return { ...state, working: event.on };
  }
}

/** One utterance of a call, by whoever said it: `at` when it first came, the audio `received` and `played` in ms, `cut` when the user spoke over it. */
export type Said = { role: "you" | "voice"; id: string; text: string; at: number; received: number; played: number; cut: boolean };
/** What a call said, kept after it ends for the transcript card: `wall` the clock when it was ready, `at` and `end` on `performance.now()`. */
export type Call = { wall: number; at: number; end: number | null; said: Said[] };
export type CallEvent =
  | { type: "ready"; at: number }
  | { type: "caption"; role: Role; id: string; text: string; at: number }
  | { type: "audio"; id: string; ms: number }
  | { type: "played"; id: string; ms: number }
  | { type: "cut" }
  | { type: "end"; at: number }
  | { type: "clear" };

export function callStep(call: Call | null, event: CallEvent): Call | null {
  if (event.type === "clear") return null;
  if (event.type === "ready") return call ?? { wall: Date.now(), at: event.at, end: null, said: [] };
  if (!call) return call;
  const change = (id: string, by: (one: Said) => Said) => ({ ...call, said: call.said.map((one) => (one.id === id ? by(one) : one)) });
  switch (event.type) {
    case "caption": {
      const { role, id, text, at } = event;
      if (role === "agent") return call;
      if (call.said.some((one) => one.id === id)) return change(id, (one) => ({ ...one, text }));
      return { ...call, said: [...call.said, { role, id, text, at, received: 0, played: 0, cut: false }] };
    }
    case "audio":
      return change(event.id, (one) => ({ ...one, received: one.received + event.ms }));
    case "played":
      return change(event.id, (one) => ({ ...one, played: event.ms }));
    case "cut": {
      const at = call.said.findLastIndex((one) => one.role === "voice" && one.played < one.received);
      return at < 0 ? call : { ...call, said: call.said.map((one, i) => (i === at ? { ...one, cut: true } : one)) };
    }
    case "end":
      return call.end === null ? { ...call, end: event.at } : call;
  }
}

let seated: Open | null = null;

/** The session's opener; null until one is seated. The mock app's fake kernel seats its own. */
export function seat(open: Open | null): void {
  seated = open;
}

export function opener(): Open | null {
  return seated;
}

export const STILL_CONNECTING = 5_000;
/** A drop reads as one only after this, or after `CUT_SHOWN` when it cut a reply: a quick reconnect shows nothing. */
export const DROP_SHOWN = 5_000;
export const CUT_SHOWN = 150;

/** The status line, with its spinner; null once ready and connected, when the timer stands in its place. */
export function statusOf(state: VoiceState, now: number): string | null {
  if (state.at === "opening") return state.asking ? "Allow microphone access to start voice" : now - state.since >= STILL_CONNECTING ? "Still connecting…" : "Connecting…";
  if (state.at !== "on" || state.status.state !== "reconnecting") return null;
  return now - state.status.since >= (state.status.cut ? CUT_SHOWN : DROP_SHOWN) ? "Reconnecting…" : null;
}
