// The page's end of `/ws/voice`: the socket, the open microphone's capture and the replies' playback.
// Not `openSocket`: a voice connection is a billed provider session that ends with its socket, so
// it never reconnects, and its client `audio` is binary. Nothing here logs: audio stays off `console`.
import { setting, subscribe } from "@taji/plugin/state/settings";
import { decode, encode, type VoiceFrame } from "@taji/plugin/state/socket";
import { wireToken } from "@taji/plugin/state/wire";
import type { Report } from "./stretch";
import playUrl from "./voice.play.worklet.ts?worker&url";
import workletUrl from "./voice.worklet.ts?worker&url";
import type { Ended, Open } from "./voiceState";

const MICROPHONE: Ended = { reason: "microphone", say: "Taji can't use the microphone. Allow it for Taji in your system or browser settings, then turn voice on." };
const CLOSED: Ended = { reason: "closed", say: "Voice lost its connection to Taji." };
const UNPLUGGED: Ended = { reason: "microphone", say: "The microphone was disconnected. Turn voice on to use another." };

/** A microphone as `voice.microphone` keeps it. */
type Mic = { id: string; label: string };

/** PCM s16le of samples in -1..1, clamped. */
export function pcm16(samples: Float32Array): Uint8Array {
  const out = new DataView(new ArrayBuffer(samples.length * 2));
  samples.forEach((s, i) => {
    const x = Math.max(-1, Math.min(1, s));
    out.setInt16(i * 2, x < 0 ? x * 0x8000 : x * 0x7fff, true);
  });
  return new Uint8Array(out.buffer);
}

export function rms(samples: Float32Array): number {
  let sum = 0;
  for (const s of samples) sum += s * s;
  return samples.length ? Math.sqrt(sum / samples.length) : 0;
}

// Echo cancellation: off, the microphone hears the page's own playback at about 270× the room; `"all"` delivers
// silence. No gain control: Chrome's moves the OS's input volume and leaves it moved.
const CLEAN = { echoCancellation: true, noiseSuppression: true, autoGainControl: false };

/** The kept microphone by its id, then by its label, as an id belongs to the page's origin, which moves with the port;
 *  else the default. */
function microphone(kept: Mic | null): Promise<MediaStream> {
  const ask = (audio: MediaTrackConstraints) => navigator.mediaDevices.getUserMedia({ audio });
  if (!kept) return ask(CLEAN);
  return ask({ ...CLEAN, deviceId: { exact: kept.id } }).catch(async (e: unknown) => {
    if (!(e instanceof Object && "name" in e && (e.name === "OverconstrainedError" || e.name === "NotFoundError"))) throw e;
    const named = (await navigator.mediaDevices.enumerateDevices()).find((one) => one.kind === "audioinput" && one.label === kept.label);
    return ask(named ? { ...CLEAN, deviceId: { exact: named.deviceId } } : CLEAN);
  });
}

export const openVoice: Open = (desk, on, provider) => {
  const ws = new WebSocket(`${location.protocol === "https:" ? "wss" : "ws"}://${location.host}/ws/voice`);
  ws.binaryType = "arraybuffer";
  // The one context for playback and capture, made now, inside the click that turned voice on, so autoplay
  // admits it (iOS starts one made later suspended). It runs at the device's rate: the playback worklet resamples
  // from `output_hz`, the capture worklet to `input_hz`.
  const audio = new AudioContext();
  const loaded = Promise.all([audio.audioWorklet.addModule(workletUrl), audio.audioWorklet.addModule(playUrl)]);
  let stream: MediaStream | null = null;
  let kept = setting<Mic | null>("voice.microphone", null);
  let asked = false;
  let inputHz = 0;
  let capture: { node: AudioWorkletNode; source: MediaStreamAudioSourceNode | null; hz: number } | null = null;
  let hello = false;
  let done = false;
  let muted = false;
  let silent = false;
  let speed = 1;
  // Made at the first `ready`, which names `output_hz`; what is posted before then waits on it.
  let player: Promise<AudioWorkletNode> | null = null;
  let outputHz = 0;
  /** The last utterance sent to the player and its samples so far: playback is over once the player has played them all. */
  let last: { id: string; samples: number } | null = null;
  // `drain`: the context closes once the player has played what it holds.
  let draining = false;
  /** The user's utterance being heard: final once another utterance's caption or audio arrives. */
  let heard: { id: string; text: string } | null = null;
  // Gain is the kept volume, 0 while the voice is muted; every reply plays through the analyser after it, so the icon
  // follows what is audible, not what has arrived.
  const gain = audio.createGain();
  const analyser = audio.createAnalyser();
  gain.connect(analyser);
  analyser.connect(audio.destination);
  const loud = () => void (gain.gain.value = silent ? 0 : setting<number>("voice.volume", 100) / 100);
  loud();
  const sampled = new Float32Array(analyser.fftSize);
  const output = () => {
    analyser.getFloatTimeDomainData(sampled);
    return rms(sampled);
  };
  let seq = -1;

  const send = (msg: object) => {
    if (!hello || done) return false;
    ws.send(JSON.stringify(msg));
    return true;
  };
  const start = () => send({ type: "start", desk, provider: provider ?? null, voice: provider ? setting<string | null>(`voice.${provider}.voice`, null) : null });
  const post = (msg: object) => void player?.then((node) => node.port.postMessage(msg));

  const swap = async () => {
    const next = setting<Mic | null>("voice.microphone", null);
    if (next?.id === kept?.id) return;
    kept = next;
    if (!stream) return;
    const granted = await microphone(kept).catch(() => null);
    if (done) return granted?.getTracks().forEach((track) => track.stop());
    if (!granted) return finish(MICROPHONE);
    stream.getTracks().forEach((track) => track.stop());
    take(granted);
  };
  const unsubscribe = subscribe(() => {
    loud();
    void swap();
  });

  // `drain`: the end is the voice's goodbye, which the provider finished generating before the page played it, so the
  // context closes once the player has played it; the microphone and the socket go now.
  const release = (drain = false) => {
    if (done) return;
    done = true;
    unsubscribe();
    stream?.getTracks().forEach((track) => track.stop());
    if (drain && last) draining = true;
    else void audio.close();
    ws.close();
  };
  const finish = (e: Ended) => {
    if (done) return;
    release(e.reason === "hung_up" || e.reason === "idle");
    on.ended(e);
  };

  /** The microphone's source into the capture node, built again for a new stream or a new `hz`. */
  const listen = async (hz: number) => {
    if (capture?.hz !== hz) {
      capture?.source?.disconnect();
      capture = null;
      await loaded;
      if (done || !stream || capture) return;
      const node = new AudioWorkletNode(audio, "voice-capture", { numberOfOutputs: 0, processorOptions: { hz } });
      node.port.onmessage = ({ data }: MessageEvent<Float32Array>) => {
        if (done) return;
        // Zeros of the same length, not nothing: the provider's clock and voice detection keep running.
        const heard = muted ? new Float32Array(data.length) : data;
        ws.send(encode({ type: "audio" }, pcm16(heard)));
        on.level(rms(heard), output());
      };
      capture = { node, source: null, hz };
    }
    capture.source?.disconnect();
    capture.source = audio.createMediaStreamSource(stream!);
    capture.source.connect(capture.node);
  };

  const take = (granted: MediaStream) => {
    stream = granted;
    // `ended` is the device gone (unplugged, revoked); `stop()` never fires it.
    for (const track of granted.getAudioTracks()) track.onended = () => finish(UNPLUGGED);
    if (inputHz) void listen(inputHz);
  };

  const quiet = () => {
    if (last) on.speaking(false);
    last = null;
    if (!draining) return;
    draining = false;
    void audio.close();
  };
  const reported = ({ data }: MessageEvent<Report>) => {
    if ("cleared" in data) {
      const { id, ms } = data.cleared;
      if (id !== null) {
        send({ type: "played", id, ms });
        on.played(id, ms);
      }
      return quiet();
    }
    on.played(data.id, data.ms);
    if (last?.id === data.id && data.ms >= Math.round((last.samples / outputHz) * 1000)) quiet();
  };
  const play = (id: string, pcm: Uint8Array) => {
    const samples = pcm.byteLength >> 1;
    if (!samples) return;
    if (!last) on.speaking(true);
    last = { id, samples: (last?.id === id ? last.samples : 0) + samples };
    post({ type: "audio", id, pcm });
    on.audio(id, (samples / outputHz) * 1000);
  };

  /** The heard utterance is over. */
  const settle = () => {
    if (heard) on.caption("you", heard.id, heard.text, true);
    heard = null;
  };

  // At the first `ready`, so an `ended` before it (not linked, vault locked, no agent) never prompts for the microphone.
  const ask = () => {
    asked = true;
    microphone(kept).then(
      (granted) => {
        if (done) return granted.getTracks().forEach((track) => track.stop());
        take(granted);
      },
      // Closing the socket ends the kernel's session.
      () => finish(MICROPHONE),
    );
  };

  ws.onopen = () => ws.send(JSON.stringify({ type: "auth", token: wireToken() }));
  ws.onmessage = ({ data }: MessageEvent) => {
    if (done || !(data instanceof ArrayBuffer)) return;
    const { header: frame, arrow } = decode(data);
    const header = frame as VoiceFrame;
    // The kernel replays nothing, so a gap ends the session.
    if (!("seq" in header) || header.seq !== seq + 1) return ws.close();
    seq = header.seq;
    switch (header.type) {
      case "hello":
        hello = true;
        return start();
      case "ready": {
        inputHz = header.input_hz;
        if (!player) {
          outputHz = header.output_hz;
          player = loaded.then(() => {
            const node = new AudioWorkletNode(audio, "voice-play", { numberOfInputs: 0, processorOptions: { output_hz: outputHz } });
            node.port.onmessage = reported;
            node.connect(gain);
            node.port.postMessage({ type: "speed", speed });
            return node;
          });
        }
        if (stream && capture?.hz !== inputHz) void listen(inputHz);
        else if (!asked) ask();
        return on.ready({ provider: header.provider, name: header.name, voice: header.voice, desk: header.desk, session: header.session });
      }
      case "caption":
        if (header.role !== "you" || heard?.id !== header.id) settle();
        if (header.role === "you") heard = { id: header.id, text: header.text };
        return on.caption(header.role, header.id, header.text, false);
      case "audio":
        settle();
        if (arrow) play(header.id, arrow);
        return;
      case "cut":
        post({ type: "clear" });
        return on.cut();
      case "status":
        return on.status(header.state, header.cut);
      case "ended":
        return finish({ reason: header.reason, say: header.say });
    }
  };
  ws.onclose = () => finish(CLOSED);

  return {
    rebind: (next) => {
      desk = next;
      start();
    },
    mute: (on) => void (muted = on),
    muteVoice: (on) => {
      silent = on;
      loud();
    },
    speed: (next) => {
      speed = next;
      post({ type: "speed", speed });
    },
    close: () => release(),
  };
};
