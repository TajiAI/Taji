import { expect, test } from "bun:test";
import { type Ended, type Line, OFF, type On, type Ready, SPEEDS, speedOf, step, type VoiceEvent, type VoiceState } from "./voiceState";

const ended: Ended = { reason: "provider", say: "OpenAI ended the conversation." };
const READY: Ready = { provider: "openai", name: "OpenAI", voice: "marin", desk: "d1", session: "v1" };
const opening: VoiceState = { at: "opening", since: 100, asking: false };
const on: On = {
  at: "on",
  provider: "openai",
  name: "OpenAI",
  voice: "marin",
  desk: "d1",
  readyAt: 900,
  status: { state: "listening" },
  speaking: false,
  micMuted: false,
  voiceMuted: false,
  speed: 1,
  minimized: false,
  heard: null,
  replies: [],
  working: false,
};
const speaking: On = { ...on, speaking: true };
const said: VoiceState = { at: "off", said: ended };
const line = (id: string, more: Partial<Line> = {}): Line => ({ id, text: "", received: 0, played: 0, cut: false, ...more });

const EVENTS: VoiceEvent[] = [
  { type: "open", at: 1 },
  { type: "asking", on: true },
  { type: "off" },
  { type: "dismiss" },
  { type: "ready", ready: READY, at: 1, speed: 1, working: false },
  { type: "speaking", on: true },
  { type: "caption", role: "voice", id: "v1", text: "Hi.", final: false, at: 1 },
  { type: "audio", id: "v1", ms: 40 },
  { type: "played", id: "v1", ms: 40 },
  { type: "cut" },
  { type: "status", state: "reconnecting", cut: false, at: 1 },
  { type: "mute", what: "mic", on: true },
  { type: "speed", speed: 1.5 },
  { type: "minimize", on: true },
  { type: "working", on: true },
  { type: "ended", ended },
];

test("open, ready, off, dismiss and ended move between the three phases", () => {
  expect(step(OFF, { type: "open", at: 100 })).toEqual(opening);
  expect(step(said, { type: "open", at: 100 })).toEqual(opening);
  expect(step(opening, { type: "asking", on: true })).toEqual({ ...opening, asking: true });
  expect(step(opening, { type: "ready", ready: READY, at: 900, speed: 1, working: false })).toEqual(on);
  for (const from of [OFF, said, opening, on, speaking]) expect(step(from, { type: "ended", ended })).toEqual(said);
  expect(step(opening, { type: "off" })).toBe(OFF);
  expect(step(speaking, { type: "off" })).toBe(OFF);
  expect(step(said, { type: "dismiss" })).toBe(OFF);
});

test("ready carries the layer's kept speed, any value off the six stops reading as 1, and whether the chat works", () => {
  expect(SPEEDS).toEqual([0.75, 1, 1.25, 1.5, 1.75, 2]);
  const ready = (speed: number, working = false) => step(opening, { type: "ready", ready: READY, at: 900, speed, working }) as On;
  expect(ready(1.25).speed).toBe(1.25);
  expect(ready(1.3).speed).toBe(1);
  expect(ready(0).speed).toBe(1);
  expect(ready(1, true).working).toBe(true);
  expect([0.75, 2, 3, Number.NaN].map(speedOf)).toEqual([0.75, 2, 1, 1]);
});

test("a re-bind's ready changes the provider, voice and desk and keeps the timer, mutes, speed and lines", () => {
  const busy: On = { ...speaking, micMuted: true, speed: 1.5, replies: [line("v1", { text: "Hi." })] };
  const next = step(busy, { type: "ready", ready: { ...READY, name: "OpenAI Realtime", voice: "cedar", desk: "d2" }, at: 5000, speed: 1, working: true });
  expect(next).toEqual({ ...busy, name: "OpenAI Realtime", voice: "cedar", desk: "d2" });
});

test("the user's line replaces the voice's lines; a final one keeps its end time", () => {
  const replied: On = { ...on, replies: [line("v1", { text: "Earlier." })] };
  const hearing = step(replied, { type: "caption", role: "you", id: "u1", text: "What's", final: false, at: 1000 }) as On;
  expect(hearing.heard).toEqual({ id: "u1", text: "What's", end: null });
  expect(hearing.replies).toEqual([]);
  const heard = step(hearing, { type: "caption", role: "you", id: "u1", text: "What's the trend?", final: true, at: 1500 }) as On;
  expect(heard.heard).toEqual({ id: "u1", text: "What's the trend?", end: 1500 });
  expect(step(heard, { type: "caption", role: "agent", id: "a1", text: "[answer] Up.", final: true, at: 1600 })).toBe(heard);
});

test("the voice's lines gather text, received audio and played audio by utterance id, in arrival order", () => {
  let state: VoiceState = { ...on, heard: { id: "u1", text: "Trend?", end: 1500 } };
  state = step(state, { type: "caption", role: "voice", id: "v1", text: "Up on the day.", final: false, at: 1600 });
  state = step(state, { type: "audio", id: "v1", ms: 2000 });
  state = step(state, { type: "audio", id: "v1", ms: 2000 });
  state = step(state, { type: "played", id: "v1", ms: 1800 });
  state = step(state, { type: "caption", role: "voice", id: "v1", text: "Up on the day. Volume is light.", final: true, at: 1700 });
  state = step(state, { type: "audio", id: "v2", ms: 500 });
  expect((state as On).heard).toEqual({ id: "u1", text: "Trend?", end: 1500 });
  expect((state as On).replies).toEqual([line("v1", { text: "Up on the day. Volume is light.", received: 4000, played: 1800 }), line("v2", { received: 500 })]);
  expect(step(state, { type: "played", id: "v9", ms: 40 })).toBe(state);
});

test("a cut marks the line still playing, and nothing when none is", () => {
  const playing: On = { ...on, replies: [line("v1", { received: 1000, played: 1000 }), line("v2", { received: 4000, played: 1800 }), line("v3")] };
  const cut = step(playing, { type: "cut" }) as On;
  expect(cut.replies.map((one) => one.cut)).toEqual([false, true, false]);
  expect(step(cut, { type: "played", id: "v2", ms: 1840 })).toEqual({ ...cut, replies: [cut.replies[0]!, { ...cut.replies[1]!, played: 1840 }, cut.replies[2]!] });
  const heardWhole: On = { ...on, replies: [line("v1", { received: 1000, played: 1000 }), line("v2")] };
  expect(step(heardWhole, { type: "cut" })).toBe(heardWhole);
});

test("reconnecting holds its start and whether a reply was cut; listening or audio ends it", () => {
  const dropped = step(on, { type: "status", state: "reconnecting", cut: true, at: 7000 }) as On;
  expect(dropped.status).toEqual({ state: "reconnecting", since: 7000, cut: true });
  expect((step(dropped, { type: "status", state: "listening", cut: false, at: 9000 }) as On).status).toEqual({ state: "listening" });
  expect((step(dropped, { type: "audio", id: "v4", ms: 40 }) as On).status).toEqual({ state: "listening" });
});

test("the user's acts: mutes, speed, minimize; and the chat's working", () => {
  expect(step(on, { type: "mute", what: "mic", on: true })).toEqual({ ...on, micMuted: true });
  expect(step(on, { type: "mute", what: "voice", on: true })).toEqual({ ...on, voiceMuted: true });
  expect(step(on, { type: "speed", speed: 1.75 })).toEqual({ ...on, speed: 1.75 });
  expect(step(on, { type: "speed", speed: 3 })).toEqual({ ...on, speed: 1 });
  expect(step(on, { type: "minimize", on: true })).toEqual({ ...on, minimized: true });
  expect(step(on, { type: "working", on: true })).toEqual({ ...on, working: true });
  expect(step(on, { type: "speaking", on: true })).toEqual(speaking);
});

test("every pair the table does not list returns the state itself", () => {
  const listed: Record<VoiceState["at"], VoiceEvent["type"][]> = {
    off: ["open", "dismiss", "ended"],
    opening: ["asking", "ready", "off", "ended"],
    on: ["ready", "speaking", "caption", "audio", "played", "cut", "status", "mute", "speed", "minimize", "working", "off", "ended"],
  };
  for (const from of [OFF, said, opening, on])
    for (const event of EVENTS) if (!listed[from.at].includes(event.type)) expect(step(from, event), `${from.at} ${event.type}`).toBe(from);
  expect(step(OFF, { type: "dismiss" })).toBe(OFF);
});
