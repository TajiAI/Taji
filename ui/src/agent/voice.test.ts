import { afterEach, expect, mock, test } from "bun:test";
import { hold } from "@taji/plugin/state/settings";
import { decode, encode } from "@taji/plugin/state/socket";

mock.module("./voice.worklet.ts?worker&url", () => ({ default: "/app/assets/voice.worklet.js" }));
mock.module("./voice.play.worklet.ts?worker&url", () => ({ default: "/app/assets/voice.play.worklet.js" }));
/** Every voice a test opened, closed after it: an open one follows the kept settings. */
const opened: { close(): void }[] = [];
afterEach(() => opened.splice(0).forEach((voice) => voice.close()));
const { openVoice, pcm16, rms } = await import("./voice");

class FakeSocket {
  static last: FakeSocket;
  binaryType = "";
  sent: (string | Uint8Array)[] = [];
  closed = false;
  onopen: (() => void) | null = null;
  onmessage: ((m: { data: ArrayBuffer }) => void) | null = null;
  onclose: (() => void) | null = null;
  constructor(readonly url: string) {
    FakeSocket.last = this;
  }
  send(data: string | Uint8Array) {
    this.sent.push(data);
  }
  /** The `type` of each text frame sent, and `audio` for each binary frame. */
  types() {
    return this.sent.map((m) => (typeof m === "string" ? JSON.parse(m).type : "audio"));
  }
  close() {
    if (this.closed) return;
    this.closed = true;
    this.onclose?.();
  }
  frame(header: object, bytes = new Uint8Array()) {
    this.onmessage?.({ data: encode(header, bytes).buffer });
  }
}

/** What the playback analyser reads: a constant signal. */
const analysed = { level: 0 };
/** Every context made, every worklet node by name (the last of each), the options of every capture node, every gain. */
const contexts: FakeContext[] = [];
type FakeNode = { port: { onmessage: ((m: { data: unknown }) => void) | null; posted: unknown[] } };
const worklets: Record<string, FakeNode> = {};
const nodes: unknown[] = [];
const gains: { gain: { value: number } }[] = [];
let sources = 0;
class FakeContext {
  constructor() {
    contexts.push(this);
  }
  destination = {};
  audioWorklet = { addModule: async () => {} };
  closed = 0;
  close = async () => void this.closed++;
  createGain = () => {
    const gain = { gain: { value: 1 }, connect() {} };
    gains.push(gain);
    return gain;
  };
  createAnalyser = () => ({
    fftSize: 8,
    connect() {},
    getFloatTimeDomainData: (into: Float32Array) => void into.fill(analysed.level),
  });
  createMediaStreamSource = () => (sources++, { connect() {}, disconnect() {} });
}

Object.assign(globalThis, {
  WebSocket: FakeSocket,
  AudioContext: FakeContext,
  AudioWorkletNode: class {
    port = { onmessage: null, posted: [] as unknown[], postMessage(m: unknown) { this.posted.push(m); } };
    constructor(_ctx: unknown, name: string, options: unknown) {
      if (name === "voice-capture") nodes.push(options);
      worklets[name] = this as unknown as FakeNode;
    }
    connect() {}
  },
  location: { protocol: "http:", host: "127.0.0.1:7780" },
});
const asked: { audio: MediaTrackConstraints }[] = [];
/** Device ids `getUserMedia` refuses as `OverconstrainedError`. */
const gone = new Set<string>();
/** What `enumerateDevices` lists. */
const devices: { kind: string; deviceId: string; label: string }[] = [];
type Track = { stop(): void; onended: (() => void) | null; stopped: number };
/** The last microphone track granted. */
let track: Track;
Object.defineProperty(globalThis.navigator, "mediaDevices", {
  value: {
    getUserMedia: async (constraints: { audio: { deviceId?: { exact: string } } }) => {
      asked.push(constraints);
      const id = constraints.audio.deviceId?.exact;
      if (id && gone.has(id)) throw Object.assign(new Error("gone"), { name: "OverconstrainedError" });
      const granted: Track = { stopped: 0, stop: () => void granted.stopped++, onended: null };
      track = granted;
      return { getTracks: () => [granted], getAudioTracks: () => [granted] };
    },
    enumerateDevices: async () => devices,
  },
  configurable: true,
});

const events = () => {
  const ended: unknown[] = [];
  const speaking: boolean[] = [];
  const levels: [number, number][] = [];
  const heard: unknown[][] = [];
  const on = {
    ready() {},
    caption: (...args: unknown[]) => void heard.push(["caption", ...args]),
    audio: (...args: unknown[]) => void heard.push(["audio", ...args]),
    played: (...args: unknown[]) => void heard.push(["played", ...args]),
    cut: () => void heard.push(["cut"]),
    status: (...args: unknown[]) => void heard.push(["status", ...args]),
    level: (i: number, o: number) => void levels.push([i, o]),
    speaking: (v: boolean) => void speaking.push(v),
    ended: (e: unknown) => void ended.push(e),
  };
  return { on, ended, speaking, levels, heard };
};

const READY = { type: "ready", provider: "openai", name: "OpenAI", voice: "marin", desk: "d", session: "s", input_hz: 24000, output_hz: 24000 };
const tick = () => new Promise((resolve) => setTimeout(resolve, 0));

/** An open voice past `ready`, its capture built. */
async function session(provider?: string) {
  const seen = events();
  const voice = openVoice("d", seen.on, provider);
  opened.push(voice);
  const ws = FakeSocket.last;
  await tick();
  ws.frame({ type: "hello", seq: 0 });
  ws.frame({ ...READY, seq: 1 });
  await tick();
  const chunk = (level = 0) => worklets["voice-capture"]!.port.onmessage!({ data: new Float32Array(960).fill(level) });
  const play = worklets["voice-play"]!.port;
  /** The player's report, as its worklet posts it. */
  const report = (data: unknown) => play.onmessage!({ data });
  return { voice, ws, chunk, play, report, ...seen };
}

/** The text frames sent of `type`. */
const sentOf = (ws: FakeSocket, type: string) => ws.sent.filter((m): m is string => typeof m === "string").map((m) => JSON.parse(m)).filter((m) => m.type === type);

test("encode then decode round-trips a header and bytes; the first four bytes are the header length LE", () => {
  const out = encode({ type: "audio", id: "c1", seq: 3 }, new Uint8Array([1, 2, 3]));
  const length = JSON.stringify({ type: "audio", id: "c1", seq: 3 }).length;
  expect([...out.slice(0, 4)]).toEqual([length, 0, 0, 0]);
  const { header, arrow } = decode(out.buffer);
  expect(header).toEqual({ type: "audio", id: "c1", seq: 3 });
  expect([...arrow!]).toEqual([1, 2, 3]);
});

test("Float32 becomes Int16 LE, clamped; a chunk's RMS", () => {
  const view = new DataView(pcm16(new Float32Array([-1, 1, 0, 2])).buffer);
  expect([0, 1, 2, 3].map((i) => view.getInt16(i * 2, true))).toEqual([-32768, 32767, 0, 32767]);
  expect(rms(new Float32Array([0.5, -0.5, 0.5, -0.5]))).toBe(0.5);
});

test("a frame skipping a seq closes the socket and calls ended once", async () => {
  const { on, ended } = events();
  openVoice("d", on);
  const ws = FakeSocket.last;
  await new Promise((resolve) => setTimeout(resolve, 0));
  ws.frame({ type: "hello", seq: 0 });
  expect(ws.sent.some((m) => typeof m === "string" && JSON.parse(m).type === "start")).toBe(true);
  ws.frame({ type: "cut", seq: 2 });
  expect(ws.closed).toBe(true);
  ws.frame({ type: "cut", seq: 3 });
  expect(ended).toEqual([{ reason: "closed", say: "Voice lost its connection to Taji." }]);
});

test("every chunk is sent as audio from the moment the microphone is connected, and no talk frame exists", async () => {
  const { voice, ws, chunk } = await session();
  chunk();
  chunk();
  chunk();
  expect(ws.types()).toEqual(["start", "audio", "audio", "audio"]);
  const { header, arrow } = decode((ws.sent[1] as Uint8Array).buffer as ArrayBuffer);
  expect(header.type).toBe("audio");
  expect(arrow!.length).toBe(1920);
  expect("talk" in voice).toBe(false);
});

test("muted, each chunk is sent as zeros of its length and reports level 0; unmuted, the chunk is sent again", async () => {
  const { voice, ws, chunk, levels } = await session();
  const sent = (i: number) => decode((ws.sent[i] as Uint8Array).buffer as ArrayBuffer).arrow!;
  voice.mute(true);
  chunk(0.5);
  expect(sent(1).length).toBe(1920);
  expect(sent(1).every((byte) => byte === 0)).toBe(true);
  expect(levels).toEqual([[0, 0]]);
  voice.mute(false);
  chunk(0.5);
  expect(sent(2).length).toBe(1920);
  expect(sent(2).some((byte) => byte !== 0)).toBe(true);
  expect(levels.at(-1)).toEqual([0.5, 0]);
});

test("the microphone is asked once at the first ready, with echo cancellation on", async () => {
  asked.length = 0;
  const { ws } = await session();
  expect(asked).toEqual([{ audio: { echoCancellation: true, noiseSuppression: true, autoGainControl: false } }]);
  ws.frame({ ...READY, seq: 2 });
  await tick();
  expect(asked.length).toBe(1);
});

test("one context, made when voice is turned on, plays and captures; the worklet is told input_hz", async () => {
  contexts.length = 0;
  nodes.length = 0;
  const seen = events();
  opened.push(openVoice("d", seen.on));
  expect(contexts.length).toBe(1);
  const ws = FakeSocket.last;
  ws.frame({ type: "hello", seq: 0 });
  ws.frame({ ...READY, input_hz: 16000, seq: 1 });
  await tick();
  await tick();
  expect(contexts.length).toBe(1);
  expect(nodes).toEqual([{ numberOfOutputs: 0, processorOptions: { hz: 16000 } }]);
});

test("an unplugged microphone ends voice once and closes the socket", async () => {
  const { ws, ended } = await session();
  track.onended!();
  track.onended!();
  expect(ended).toEqual([{ reason: "microphone", say: "The microphone was disconnected. Turn voice on to use another." }]);
  expect(ws.closed).toBe(true);
});

test("each chunk reports the microphone's and the playback's RMS", async () => {
  const { chunk, levels } = await session();
  analysed.level = 0.25;
  chunk(0.5);
  analysed.level = 0;
  chunk(0);
  expect(levels).toEqual([
    [0.5, 0.25],
    [0, 0],
  ]);
});

test("audio goes to the playback worklet tagged by its utterance; speaking ends when the player has played it all", async () => {
  const { ws, play, report, speaking, heard } = await session();
  ws.frame({ type: "audio", id: "c2", seq: 2 }, new Uint8Array(480));
  ws.frame({ type: "audio", id: "c2", seq: 3 }, new Uint8Array(480));
  await tick();
  expect(play.posted.filter((m) => (m as { type: string }).type === "audio").map((m) => (m as { id: string }).id)).toEqual(["c2", "c2"]);
  expect(heard).toEqual([
    ["audio", "c2", 10],
    ["audio", "c2", 10],
  ]);
  expect(speaking).toEqual([true]);
  report({ id: "c2", ms: 10, level: 0.1 });
  expect(speaking).toEqual([true]);
  report({ id: "c2", ms: 20, level: 0.1 });
  expect(speaking).toEqual([true, false]);
  expect(heard.slice(2)).toEqual([
    ["played", "c2", 10],
    ["played", "c2", 20],
  ]);
});

test("speed reaches the worklet: the one set before ready when it is made, then each change at once", async () => {
  const seen = events();
  const voice = openVoice("d", seen.on);
  opened.push(voice);
  voice.speed(1.5);
  const ws = FakeSocket.last;
  ws.frame({ type: "hello", seq: 0 });
  ws.frame({ ...READY, seq: 1 });
  await tick();
  const play = worklets["voice-play"]!.port;
  expect(play.posted).toEqual([{ type: "speed", speed: 1.5 }]);
  voice.speed(2);
  await tick();
  expect(play.posted.at(-1)).toEqual({ type: "speed", speed: 2 });
});

test("the gain is the kept volume, 0 while the voice is muted", async () => {
  gains.length = 0;
  hold("voice.volume", 40);
  try {
    const { voice } = await session();
    const gain = gains[0]!.gain;
    expect(gain.value).toBe(0.4);
    voice.muteVoice(true);
    expect(gain.value).toBe(0);
    hold("voice.volume", 80);
    expect(gain.value).toBe(0);
    voice.muteVoice(false);
    expect(gain.value).toBe(0.8);
  } finally {
    hold("voice.volume", null);
  }
});

test("a cut clears the worklet and sends played for the utterance that was playing, with the player's ms", async () => {
  const { ws, play, report, speaking, heard } = await session();
  ws.frame({ type: "audio", id: "c2", seq: 2 }, new Uint8Array(48_000));
  ws.frame({ type: "cut", seq: 3 });
  await tick();
  expect(play.posted.at(-1)).toEqual({ type: "clear" });
  expect(heard.at(-1)).toEqual(["cut"]);
  report({ cleared: { id: "c2", ms: 412 } });
  expect(sentOf(ws, "played")).toEqual([{ type: "played", id: "c2", ms: 412 }]);
  expect(heard.at(-1)).toEqual(["played", "c2", 412]);
  expect(speaking).toEqual([true, false]);
  report({ cleared: { id: null, ms: 0 } });
  expect(sentOf(ws, "played").length).toBe(1);
});

test("after hung_up or idle the microphone and socket stop at once and the context closes once the player has played what it holds; any other end closes it at once", async () => {
  for (const [reason, drains] of [["hung_up", true], ["idle", true], ["closed", false]] as const) {
    contexts.length = 0;
    const { ws, ended, report } = await session();
    const context = contexts[0]!;
    // One second of audio at 24 kHz.
    ws.frame({ type: "audio", id: "c2", seq: 2 }, new Uint8Array(48_000));
    ws.frame({ type: "ended", seq: 3, reason, say: "Goodbye." });
    expect(ended, reason).toEqual([{ reason, say: "Goodbye." }]);
    expect([track.stopped, ws.closed], reason).toEqual([1, true]);
    expect(context.closed, reason).toBe(drains ? 0 : 1);
    report({ id: "c2", ms: 999, level: 0.1 });
    expect(context.closed, reason).toBe(drains ? 0 : 1);
    report({ id: "c2", ms: 1000, level: 0.1 });
    expect(context.closed, reason).toBe(1);
  }
});

test("captions and status frames reach Hears; the user's line is final once another utterance arrives", async () => {
  const { ws, heard, ended } = await session();
  ws.frame({ type: "caption", seq: 2, id: "c2", role: "you", text: "What's", from: null });
  ws.frame({ type: "caption", seq: 3, id: "c2", role: "you", text: "What's the trend?", from: null });
  ws.frame({ type: "caption", seq: 4, id: "c3", role: "agent", text: "Up.", from: "Claude" });
  ws.frame({ type: "caption", seq: 5, id: "c4", role: "voice", text: "It's up.", from: null });
  ws.frame({ type: "status", seq: 6, state: "reconnecting", cut: true });
  ws.frame({ type: "status", seq: 7, state: "listening", cut: false });
  expect(heard).toEqual([
    ["caption", "you", "c2", "What's", false],
    ["caption", "you", "c2", "What's the trend?", false],
    ["caption", "you", "c2", "What's the trend?", true],
    ["caption", "agent", "c3", "Up.", false],
    ["caption", "voice", "c4", "It's up.", false],
    ["status", "reconnecting", true],
    ["status", "listening", false],
  ]);
  expect([ended, ws.closed]).toEqual([[], false]);
});

test("start carries the provider and its kept voice", async () => {
  hold("voice.openai.voice", "cedar");
  try {
    const { ws } = await session("openai");
    expect(sentOf(ws, "start")).toEqual([{ type: "start", desk: "d", provider: "openai", voice: "cedar" }]);
  } finally {
    hold("voice.openai.voice", null);
  }
});

test("the kept microphone is asked for by id; a gone one falls back to the default", async () => {
  hold("voice.microphone", { id: "usb", label: "USB Microphone" });
  try {
    asked.length = 0;
    const { ended } = await session();
    expect(asked.map((one) => one.audio.deviceId)).toEqual([{ exact: "usb" }]);
    gone.add("usb");
    asked.length = 0;
    const fallen = await session();
    await tick();
    expect(asked.map((one) => one.audio.deviceId)).toEqual([{ exact: "usb" }, undefined]);
    expect([ended, fallen.ended]).toEqual([[], []]);
  } finally {
    gone.clear();
    hold("voice.microphone", null);
  }
});

test("a kept microphone whose id is refused is asked for by the id listed under its label", async () => {
  hold("voice.microphone", { id: "usb", label: "USB Microphone" });
  gone.add("usb");
  devices.push({ kind: "audioinput", deviceId: "usb-here", label: "USB Microphone" });
  try {
    asked.length = 0;
    const { ended } = await session();
    await tick();
    expect(asked.map((one) => one.audio.deviceId)).toEqual([{ exact: "usb" }, { exact: "usb-here" }]);
    expect(ended).toEqual([]);
  } finally {
    devices.length = 0;
    gone.clear();
    hold("voice.microphone", null);
  }
});

test("a change of microphone during a call swaps the track", async () => {
  try {
    await session();
    const before = { track, sources };
    asked.length = 0;
    hold("voice.microphone", { id: "usb", label: "USB Microphone" });
    await tick();
    await tick();
    expect(asked.map((one) => one.audio.deviceId)).toEqual([{ exact: "usb" }]);
    expect(before.track.stopped).toBe(1);
    expect(track).not.toBe(before.track);
    expect(sources).toBe(before.sources + 1);
  } finally {
    hold("voice.microphone", null);
  }
});

test("an ended before ready never asks for the microphone", async () => {
  const { on, ended } = events();
  openVoice("d", on);
  const ws = FakeSocket.last;
  const before = asked.length;
  ws.frame({ type: "hello", seq: 0 });
  ws.frame({ type: "ended", seq: 1, reason: "not_linked", say: "Link a voice provider in Connections." });
  await tick();
  expect(asked.length).toBe(before);
  expect(ended).toEqual([{ reason: "not_linked", say: "Link a voice provider in Connections." }]);
  expect(ws.closed).toBe(true);
});

let Capture: (new (options: { processorOptions: { hz: number } }) => { process(inputs: Float32Array[][]): boolean }) | null = null;
/** What the processor made last posts. */
let posted: Float32Array[] = [];

/** The capture processor at a device rate of `rate`, told `hz`, and the chunks it posts. */
async function worklet(rate: number, hz: number) {
  Object.assign(globalThis, {
    sampleRate: rate,
    AudioWorkletProcessor: class {
      port = {
        postMessage(chunk: Float32Array, transfer: Transferable[]) {
          if (posted.length > 16) throw new Error("posting without end");
          posted.push(chunk.slice());
          // As a real port does: the transferred buffer is detached here.
          structuredClone(chunk, { transfer });
        },
      };
    },
    registerProcessor: (_: string, processor: typeof Capture) => (Capture = processor),
  });
  // The module registers once; the processor reads `sampleRate` when made.
  await import("./voice.worklet");
  const mine: Float32Array[] = (posted = []);
  return { capture: new Capture!({ processorOptions: { hz } }), posted: mine };
}

/** 30 render quanta of 128 frames, alternating 1 and 0. */
const quanta = () => Array.from({ length: 30 }, () => [[Float32Array.from({ length: 128 }, (_, i) => 1 - (i % 2))]]);

test("the capture worklet posts each 40 ms whole, after transferring the last chunk's buffer", async () => {
  const { capture, posted } = await worklet(24000, 24000);
  for (const quantum of quanta()) capture.process(quantum);
  // 3840 frames: four 960-frame chunks and 0 left over, each frame as heard.
  expect(posted.map((chunk) => chunk.length)).toEqual([960, 960, 960, 960]);
  expect(Array.from(posted[0]!.subarray(0, 4))).toEqual([1, 0, 1, 0]);
});

test("the capture worklet averages a faster device down to hz and holds a slower one up", async () => {
  const down = await worklet(48000, 24000);
  for (const quantum of quanta()) down.capture.process(quantum);
  expect(down.posted.map((chunk) => chunk.length)).toEqual([960, 960]);
  expect(down.posted.every((chunk) => chunk.every((s) => s === 0.5))).toBe(true);
  const up = await worklet(16000, 24000);
  for (const quantum of quanta()) up.capture.process(quantum);
  // 3840 frames at 16 kHz are 5760 samples at 24 kHz.
  expect(up.posted.map((chunk) => chunk.length)).toEqual([960, 960, 960, 960, 960, 960]);
  expect(Array.from(up.posted[0]!.subarray(0, 6))).toEqual([1, 0, 0, 1, 0, 0]);
});
